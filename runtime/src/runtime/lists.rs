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

    pub(super) fn projects_mut(&mut self) -> &mut [ProjectEntry] {
        match self.0.get_mut("projects.snapshot") {
            Some(EventBody::ProjectsSnapshot { projects, .. }) => projects,
            _ => &mut [],
        }
    }

    #[cfg(all(test, feature = "host"))]
    pub(super) fn restart(&self) -> Option<&EventBody> {
        self.0.get("system.restart")
    }
}
