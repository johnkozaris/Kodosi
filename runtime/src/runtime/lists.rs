//! The newest list of each kind, for an app that starts later.

use std::collections::BTreeMap;

use crate::protocol::{DeviceEntry, EventBody, ProjectEntry};

#[derive(Default)]
pub(super) struct Lists(BTreeMap<&'static str, EventBody>);

impl Lists {
    pub(super) fn keep(&mut self, list: EventBody) {
        self.0.insert(list.kind(), list);
    }

    pub(super) fn all(&self) -> impl Iterator<Item = &EventBody> {
        self.0.values()
    }

    pub(super) fn devices(&self) -> &[DeviceEntry] {
        match self.0.get("devices.list") {
            Some(EventBody::DevicesList { devices, .. }) => devices,
            _ => &[],
        }
    }

    /// Whether the list of the devices is the one of an approved device.
    pub(super) fn has_every_device(&self) -> bool {
        matches!(
            self.0.get("devices.list"),
            Some(EventBody::DevicesList {
                local_device_enrolled: true,
                ..
            })
        )
    }

    pub(super) fn people(&self) -> Option<&EventBody> {
        self.0.get("friends.snapshot")
    }

    pub(super) fn projects(&self) -> &[ProjectEntry] {
        match self.0.get("projects.snapshot") {
            Some(EventBody::ProjectsSnapshot { projects, .. }) => projects,
            _ => &[],
        }
    }

    pub(super) fn project_name(&self, id: &str) -> Option<String> {
        let project = self.projects().iter().find(|project| project.id == id)?;
        Some(project.name.clone())
    }

    /// The names of the person's devices, without their recovery keys.
    pub(super) fn device_names(&self) -> BTreeMap<String, String> {
        let devices = self.devices().iter().filter(|device| !device.recovery_key);
        devices
            .map(|device| (device.device_id.clone(), device.label.clone()))
            .collect()
    }

    /// Changes the projects in their list, and gives the list back as the apps get it.
    pub(super) fn change_projects(
        &mut self,
        change: impl FnOnce(&mut [ProjectEntry]),
    ) -> Option<EventBody> {
        let list = self.0.get_mut("projects.snapshot")?;
        if let EventBody::ProjectsSnapshot { projects, .. } = list {
            change(projects);
        }
        Some(list.clone())
    }

    #[cfg(all(test, feature = "host"))]
    pub(super) fn restart(&self) -> Option<&EventBody> {
        self.0.get("system.restart")
    }
}
