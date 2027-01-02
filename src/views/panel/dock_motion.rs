//! Fixed dock hit boxes with an interruptible, paint-only magnification ripple.
use bd_gui::motion::{CONTROL, LEAVE, MotionValue};
use bd_gui::ui::{Bounds, Pixels, Point, Window, prelude::*, px};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, time::Instant};

type Slots = Rc<RefCell<Vec<(String, Bounds<Pixels>)>>>;

#[derive(Default)]
pub(super) struct DockMotion {
    slots: Slots,
    scales: BTreeMap<String, MotionValue>,
    now: Option<Instant>,
}

fn ripple(distance: f32) -> f32 {
    // One app slot is 42px (38px plus a gap). Limit the effect to its
    // immediate neighbours, with a smooth falloff across their shared edge.
    let t = (1. - distance.abs() / 72.).clamp(0., 1.);
    0.27 * t * t * (3. - 2. * t)
}

impl DockMotion {
    pub(super) fn update(&mut self, window: &Window, reduced: bool, now: Instant) -> bool {
        let pointer = window.mouse_position();
        let hovered = window.is_window_hovered();
        self.advance(pointer, hovered, reduced, now)
    }

    fn advance(
        &mut self,
        pointer: Point<Pixels>,
        hovered: bool,
        reduced: bool,
        now: Instant,
    ) -> bool {
        let slots = std::mem::take(&mut self.slots);
        let slots = slots.borrow();
        let active = hovered
            && !reduced
            && slots.iter().any(|(_, rect)| {
                // Bridge the four-pixel visual gap without expanding actual hit targets.
                pointer.x >= rect.origin.x - px(2.)
                    && pointer.x <= rect.origin.x + rect.size.width + px(2.)
                    && pointer.y >= rect.origin.y
                    && pointer.y <= rect.origin.y + rect.size.height
            });
        self.scales
            .retain(|key, _| slots.iter().any(|(id, _)| id == key));
        for (id, rect) in slots.iter() {
            let distance = f32::from(pointer.x - rect.center().x);
            let target = if active { ripple(distance) } else { 0. };
            let scale = self
                .scales
                .entry(id.clone())
                .or_insert_with(|| MotionValue::new(0., now));
            if reduced {
                scale.snap(0., now);
            } else {
                scale.retarget(target, if active { CONTROL } else { LEAVE }, now);
            }
        }
        self.now = Some(now);
        self.scales.values().any(|value| value.is_moving(now))
    }

    pub(super) fn size(&self, key: &str, base: f32) -> f32 {
        base * (1.
            + self
                .scales
                .get(key)
                .zip(self.now)
                .map_or(0., |(v, now)| v.value(now))
                .clamp(0., 0.27))
    }

    /// Register the button's layout rectangle, never the enlarged icon.
    /// The next frame sees native pointer coordinates against these stable slots.
    pub(super) fn slot(&self, key: String) -> impl IntoElement {
        let slots = self.slots.clone();
        bd_gui::ui::canvas(
            move |bounds, _, _| slots.borrow_mut().push((key, bounds)),
            |_, (), _, _| {},
        )
        .absolute()
        .size_full()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bd_gui::ui::{point, px, size};
    fn layout(motion: &DockMotion) {
        for (id, center) in [("a", 20.), ("b", 62.), ("c", 104.), ("d", 146.)] {
            motion.slots.borrow_mut().push((
                id.into(),
                Bounds {
                    origin: point(px(center - 19.), px(10.)),
                    size: size(px(38.), px(32.)),
                },
            ));
        }
    }
    #[test]
    fn pulse_grows_target_and_neighbors_then_settles_without_frames() {
        let start = Instant::now();
        let mut m = DockMotion::default();
        let p = point(px(62.), px(26.));
        layout(&m);
        assert!(m.advance(p, true, false, start));
        assert_eq!(m.size("b", 23.), 23.);
        layout(&m);
        assert!(m.advance(p, true, false, start + CONTROL / 2));
        assert!(m.size("b", 23.) > m.size("a", 23.));
        assert!(m.size("a", 23.) > 23.);
        assert_eq!(m.size("a", 23.), m.size("c", 23.));
        assert_eq!(m.size("d", 23.), 23.);
        layout(&m);
        assert!(!m.advance(p, true, false, start + CONTROL));
        let shown = m.size("b", 23.);
        layout(&m);
        assert!(m.advance(p, false, false, start + CONTROL));
        assert_eq!(m.size("b", 23.), shown);
        layout(&m);
        assert!(!m.advance(p, false, false, start + CONTROL + LEAVE));
        assert_eq!(m.size("b", 23.), 23.);
    }
    #[test]
    fn reduced_motion_and_retargeting_do_not_jump() {
        let start = Instant::now();
        let mut m = DockMotion::default();
        layout(&m);
        m.advance(point(px(20.), px(25.)), true, false, start);
        layout(&m);
        m.advance(point(px(20.), px(25.)), true, false, start + CONTROL / 2);
        let before = m.size("a", 23.);
        layout(&m);
        m.advance(point(px(62.), px(25.)), true, false, start + CONTROL / 2);
        assert_eq!(before, m.size("a", 23.));
        layout(&m);
        assert!(!m.advance(point(px(62.), px(25.)), true, true, start + CONTROL));
        assert_eq!(m.size("a", 23.), 23.);
        assert_eq!(m.size("b", 23.), 23.);
    }
}
