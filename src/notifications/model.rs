//! Bounded session-only notification state. Payloads are plain text and actions
//! are opaque D-Bus keys, never executable commands.
use jiff::civil::DateTime;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const ACTIVE: usize = 32;
const HISTORY: usize = 96;

/// Close reason defined by the desktop notification protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Reason {
    Expired = 1,
    Dismissed = 2,
    Closed = 3,
    Other = 4,
}

/// Opaque action key and human-readable label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    pub key: String,
    pub label: String,
}

/// One immutable view of a received notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub id: u32,
    pub revision: u64,
    pub app: String,
    pub summary: String,
    pub body: String,
    pub actions: Vec<Button>,
    pub resident: bool,
    /// Stays in view until someone deals with it.
    pub critical: bool,
    pub at: DateTime,
    pub expires: Option<Instant>,
}

/// Retained history is in memory only. No application payload is written to disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct History {
    pub notice: Notice,
    pub reason: Reason,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub active: Vec<Notice>,
    pub history: Vec<History>,
    pub unread: usize,
    pub dnd: bool,
    pub status: String,
}

pub struct Incoming {
    pub replaces: u32,
    pub app: String,
    pub summary: String,
    pub body: String,
    pub actions: Vec<String>,
    pub timeout: i32,
    pub resident: bool,
    pub critical: bool,
    pub at: DateTime,
}

#[derive(Default)]
pub struct State {
    next: u32,
    revision: u64,
    active: VecDeque<Notice>,
    history: VecDeque<History>,
    /// Everything up to this revision has been seen.
    read: u64,
    dnd: bool,
}
fn plain(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .filter(|c| !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(limit)
        .collect()
}
/// We ask for plain text, yet some apps send the protocol's simple markup.
fn without_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let name: String = rest[1..]
            .trim_start_matches('/')
            .chars()
            .take_while(char::is_ascii_alphabetic)
            .collect();
        let known = ["b", "i", "u", "a", "img", "br"].contains(&name.as_str());
        match rest.find('>').filter(|_| known) {
            Some(end) => {
                if name == "br" {
                    out.push('\n');
                }
                rest = &rest[end + 1..];
            }
            None => {
                out.push('<');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    for (code, character) in [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&apos;", "'"),
        ("&#39;", "'"),
        ("&amp;", "&"),
    ] {
        out = out.replace(code, character);
    }
    out
}
impl Notice {
    /// The action of the notification as a whole, done by clicking it.
    pub fn main_action(&self) -> Option<&str> {
        self.actions
            .iter()
            .find(|a| a.key == "default")
            .map(|a| a.key.as_str())
    }
    /// Actions that need a button of their own.
    pub fn buttons(&self) -> impl Iterator<Item = &Button> {
        self.actions.iter().filter(|a| a.key != "default")
    }
}
impl State {
    /// Arrived since history was last opened, and not dealt with since.
    fn unread(&self) -> usize {
        let missed = self.history.iter().filter(|h| h.reason == Reason::Expired);
        self.active
            .iter()
            .chain(missed.map(|h| &h.notice))
            .filter(|n| n.revision > self.read)
            .count()
    }
    /// Keep a notification that someone is pointing at.
    pub fn hold(&mut self, revision: u64, until: Instant) {
        for notice in self.active.iter_mut().filter(|n| n.revision == revision) {
            notice.expires = notice.expires.map(|at| at.max(until));
        }
    }
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            active: self.active.iter().cloned().collect(),
            history: self.history.iter().cloned().collect(),
            unread: self.unread(),
            dnd: self.dnd,
            status: String::new(),
        }
    }
    pub fn set_dnd(&mut self, enabled: bool) {
        self.dnd = enabled;
    }
    pub fn mark_read(&mut self) {
        self.read = self.revision;
    }
    pub fn clear_history(&mut self) {
        self.history.clear();
    }
    pub fn dismiss_app(&mut self, app: &str) -> Vec<u32> {
        let ids: Vec<u32> = self
            .active
            .iter()
            .filter(|n| n.app == app)
            .map(|n| n.id)
            .collect();
        for &id in &ids {
            self.close(id, None, Reason::Dismissed);
        }
        ids
    }
    pub fn dismiss_all(&mut self) -> Vec<u32> {
        let ids: Vec<u32> = self.active.iter().map(|n| n.id).collect();
        for &id in &ids {
            self.close(id, None, Reason::Dismissed);
        }
        self.read = self.revision;
        ids
    }
    pub fn insert(
        &mut self,
        input: Incoming,
        now: Instant,
    ) -> Result<(u32, Option<u32>), &'static str> {
        if input.actions.len() > 16 || !input.actions.len().is_multiple_of(2) || input.timeout < -1
        {
            return Err("Invalid notification actions or timeout");
        }
        let mut actions = Vec::new();
        for pair in input.actions.as_chunks::<2>().0 {
            if pair[0].is_empty()
                || pair[0].len() > 128
                || pair[0].chars().any(char::is_control)
                || actions.iter().any(|a: &Button| a.key == pair[0])
            {
                return Err("Invalid or duplicate notification action");
            }
            actions.push(Button {
                key: pair[0].clone(),
                label: plain(&pair[1], 80),
            });
        }
        let existing = self.active.iter().position(|n| n.id == input.replaces);
        let id = if existing.is_some() {
            input.replaces
        } else {
            self.next
                .checked_add(1)
                .ok_or("Notification IDs exhausted")?
        };
        let revision = self
            .revision
            .checked_add(1)
            .ok_or("Notification revisions exhausted")?;
        let timeout = match input.timeout {
            0 => None,
            -1 if input.critical => None,
            -1 => Some(Duration::from_secs(6)),
            n => Some(Duration::from_millis(n as u64)),
        };
        let notice = Notice {
            id,
            revision,
            app: plain(&input.app, 80),
            summary: plain(&input.summary, 160),
            body: plain(&without_markup(&input.body), 1024),
            actions,
            resident: input.resident,
            critical: input.critical,
            at: input.at,
            expires: timeout.and_then(|d| now.checked_add(d)),
        };
        self.revision = revision;
        let evicted = if let Some(index) = existing {
            self.active.remove(index);
            None
        } else {
            self.next = id;
            if self.active.len() == ACTIVE {
                let oldest = self.active.front().map(|n| n.id);
                oldest.filter(|&id| self.close(id, None, Reason::Other))
            } else {
                None
            }
        };
        self.active.push_back(notice);
        Ok((id, evicted))
    }
    pub fn close(&mut self, id: u32, revision: Option<u64>, reason: Reason) -> bool {
        let Some(i) = self
            .active
            .iter()
            .position(|n| n.id == id && revision.is_none_or(|r| n.revision == r))
        else {
            return false;
        };
        let Some(notice) = self.active.remove(i) else {
            return false;
        };
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(History { notice, reason });
        true
    }
    pub fn action(&mut self, id: u32, revision: u64, key: &str) -> Option<bool> {
        let n = self.active.iter().find(|n| {
            n.id == id && n.revision == revision && n.actions.iter().any(|a| a.key == key)
        })?;
        let dismiss = !n.resident;
        if dismiss {
            self.close(id, Some(revision), Reason::Dismissed);
        }
        Some(dismiss)
    }
    pub fn expire(&mut self, now: Instant) -> Vec<u32> {
        let ids: Vec<_> = self
            .active
            .iter()
            .filter(|n| n.expires.is_some_and(|at| now >= at))
            .map(|n| n.id)
            .collect();
        for &id in &ids {
            self.close(id, None, Reason::Expired);
        }
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn incoming() -> Incoming {
        Incoming {
            replaces: 0,
            app: "Fixture".into(),
            summary: "Hello".into(),
            body: "Plain".into(),
            actions: vec!["open".into(), "Open".into()],
            timeout: -1,
            resident: false,
            critical: false,
            at: DateTime::default(),
        }
    }
    #[test]
    fn replacement_generations_and_actions_are_current() {
        let now = Instant::now();
        let mut s = State::default();
        let (id, _) = s.insert(incoming(), now).unwrap();
        let before = s.snapshot().active[0].revision;
        let (same, _) = s
            .insert(
                Incoming {
                    replaces: id,
                    ..incoming()
                },
                now,
            )
            .unwrap();
        assert_eq!(same, id);
        assert!(!s.close(id, Some(before), Reason::Dismissed));
        let revision = s.snapshot().active[0].revision;
        assert_eq!(s.action(id, revision, "unknown"), None);
        assert_eq!(s.action(id, revision, "open"), Some(true));
        assert_eq!(s.action(id, revision, "open"), None);
        assert_eq!(s.snapshot().history[0].reason, Reason::Dismissed);
    }
    #[test]
    fn bounds_eviction_and_expiry() {
        let now = Instant::now();
        let mut s = State::default();
        for _ in 0..120 {
            s.insert(incoming(), now).unwrap();
        }
        assert_eq!(s.snapshot().active.len(), ACTIVE);
        assert!(s.snapshot().history.len() <= HISTORY);
        assert_eq!(s.expire(now + Duration::from_secs(7)).len(), ACTIVE);
        assert_eq!(s.snapshot().history.len(), HISTORY);
    }
    #[test]
    fn dnd_unread_and_group_dismissal_work_cleanly() {
        let now = Instant::now();
        let mut s = State::default();
        s.set_dnd(true);
        assert!(s.snapshot().dnd);
        s.insert(
            Incoming {
                app: "Mail".into(),
                ..incoming()
            },
            now,
        )
        .unwrap();
        s.insert(
            Incoming {
                app: "Mail".into(),
                ..incoming()
            },
            now,
        )
        .unwrap();
        s.insert(
            Incoming {
                app: "Chat".into(),
                ..incoming()
            },
            now,
        )
        .unwrap();
        assert_eq!(s.snapshot().unread, 3);
        s.mark_read();
        assert_eq!(s.snapshot().unread, 0);
        let (id, _) = s.insert(incoming(), now).unwrap();
        assert_eq!(s.snapshot().unread, 1);
        s.close(id, None, Reason::Dismissed);
        assert_eq!(s.snapshot().unread, 0, "dismissing is reading");
        s.clear_history();
        let dismissed = s.dismiss_app("Mail");
        assert_eq!(dismissed.len(), 2);
        assert_eq!(s.snapshot().active.len(), 1);
        assert_eq!(s.snapshot().active[0].app, "Chat");
        assert_eq!(s.dismiss_all().len(), 1);
        assert!(s.snapshot().active.is_empty());
        assert_eq!(s.snapshot().history.len(), 3);
        s.clear_history();
        assert!(s.snapshot().history.is_empty());
    }
    #[test]
    fn what_apps_really_send_reads_as_plain_text() {
        for (sent, shown) in [
            ("Finished <b>12</b> files", "Finished 12 files"),
            ("<a href=\"x\">Tom</a> &amp; Ann<br/>bye", "Tom & Ann\nbye"),
            ("1 < 2 and a <tag> stays", "1 < 2 and a <tag> stays"),
            ("&amp;lt; unfinished <b", "&lt; unfinished <b"),
        ] {
            assert_eq!(without_markup(sent), shown);
        }
        let mut s = State::default();
        let actions = ["default", "", "reply", "Reply"].map(String::from).to_vec();
        s.insert(
            Incoming {
                actions,
                ..incoming()
            },
            Instant::now(),
        )
        .unwrap();
        let notice = &s.snapshot().active[0];
        assert_eq!(notice.main_action(), Some("default"));
        assert_eq!(notice.buttons().count(), 1);
    }
    #[test]
    fn critical_notices_stay_and_pointed_at_ones_wait() {
        let now = Instant::now();
        let later = now + Duration::from_secs(60);
        let mut s = State::default();
        let critical = Incoming {
            critical: true,
            ..incoming()
        };
        s.insert(critical, now).unwrap();
        s.insert(incoming(), now).unwrap();
        let revision = s.snapshot().active[1].revision;
        s.hold(revision, later);
        assert!(s.expire(now + Duration::from_secs(7)).is_empty());
        assert_eq!(s.expire(later).len(), 1);
        assert!(s.snapshot().active[0].critical);
        assert_eq!(s.snapshot().unread, 2, "a missed notice stays unread");
    }
}
