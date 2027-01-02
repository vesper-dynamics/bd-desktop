//! Removable drives, for a short row each in quick settings.
use bd_system::{
    Authorization, Error, Result, System,
    storage::{Content, Drive, Snapshot, Storage, Volume},
};

/// A drive that somebody may want to open or take away.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Removable {
    pub name: String,
    pub is_mounted: bool,
    /// Encrypted, which needs a password in another program first.
    pub is_locked: bool,
    drive: Drive,
}

pub(super) fn of(now: Snapshot) -> Vec<Removable> {
    let is_outside = |drive: &Drive| {
        let plugged = matches!(drive.bus.as_deref(), Some("usb" | "ieee1394" | "sdio"));
        (drive.is_removable || plugged) && !drive.is_system && drive.has_medium
    };
    let drives = now.drives.iter().filter(|drive| is_outside(drive));
    let rows = drives.filter_map(|drive| {
        let volumes: Vec<&Volume> = now.volumes_of(drive).collect();
        let first = volumes.first()?;
        let label = volumes.iter().find_map(|volume| volume.label.clone());
        let name = label.or_else(|| drive.model.clone());
        Some(Removable {
            name: name.unwrap_or_else(|| first.device.display().to_string()),
            is_mounted: volumes.iter().any(|v| !v.mount_points.is_empty()),
            is_locked: volumes
                .iter()
                .all(|v| v.content == Content::Encrypted { is_locked: true }),
            drive: drive.clone(),
        })
    });
    rows.collect()
}

/// Make everything on the drive usable, or make it safe to unplug.
pub(crate) async fn switch(
    system: &System,
    wanted: &Removable,
    authorization: Authorization,
) -> Result<()> {
    let storage = Storage::new(system);
    let volumes = async || -> Result<Vec<Volume>> {
        let now = storage.snapshot().await?;
        Ok(now.volumes_of(&wanted.drive).cloned().collect())
    };
    if !wanted.is_mounted {
        for volume in volumes().await? {
            let is_ready = matches!(volume.content, Content::FileSystem(_));
            if is_ready && volume.mount_points.is_empty() {
                storage.mount(&volume, authorization).await?;
            }
        }
        return Ok(());
    }
    let mut done = false;
    // One call ends one mount, and a volume can have several.
    while let Some(volume) = volumes()
        .await?
        .into_iter()
        .find(|volume| !volume.mount_points.is_empty())
    {
        storage.unmount(&volume, authorization).await?;
        done = true;
    }
    let drive = &wanted.drive;
    let result = if drive.can_power_off {
        storage.power_off(drive, authorization).await
    } else if drive.can_eject {
        storage.eject(drive, authorization).await
    } else {
        Ok(())
    };
    result.map_err(|cause| match cause {
        // It can be asked again with authentication.
        Error::AuthenticationRequired => cause,
        cause if done => Error::Incomplete {
            done: "it is unmounted".into(),
            cause: Box::new(cause),
        },
        cause => cause,
    })
}
