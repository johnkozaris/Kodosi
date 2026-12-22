//! Who looks at a window that an agent uses, and who may take its control.

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::Phase;

#[derive(Clone)]
pub(crate) enum Viewer {
    Local,
    Remote {
        connection: Uuid,
        device: String,
        lifetime: CancellationToken,
    },
}

impl Viewer {
    pub(super) fn live(&self) -> bool {
        match self {
            Self::Local => true,
            Self::Remote { lifetime, .. } => !lifetime.is_cancelled(),
        }
    }

    pub(super) fn may_change(
        phase: Phase,
        owner: Option<&Viewer>,
        next: Phase,
        viewer: Option<&Viewer>,
    ) -> bool {
        match next {
            Phase::Human => match viewer {
                Some(Viewer::Local) => {
                    matches!(
                        phase,
                        Phase::Agent
                            | Phase::Live
                            | Phase::Paused
                            | Phase::Starting
                            | Phase::Pausing
                    ) || phase == Phase::Human && !matches!(owner, Some(Viewer::Local))
                }
                Some(Viewer::Remote { .. }) => {
                    matches!(phase, Phase::Agent | Phase::Live | Phase::Paused)
                        && viewer.is_some_and(|v| owner.is_none_or(|holder| holder.same(v)))
                }
                None => false,
            },
            Phase::Paused => {
                viewer.is_none()
                    && (matches!(phase, Phase::Agent | Phase::Live)
                        || phase == Phase::Human && !matches!(owner, Some(Viewer::Local)))
            }
            Phase::Agent => {
                matches!(phase, Phase::Human | Phase::Live | Phase::Paused)
                    && viewer.is_some_and(|v| owner.is_none_or(|holder| holder.same(v)))
            }
            Phase::Live => {
                matches!(phase, Phase::Agent | Phase::Paused | Phase::Human)
                    && viewer.is_some_and(|v| owner.is_none_or(|holder| holder.same(v)))
            }
            _ => false,
        }
    }

    pub(super) fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Local, Self::Local) => true,
            (
                Self::Remote {
                    connection, device, ..
                },
                Self::Remote {
                    connection: id,
                    device: peer,
                    ..
                },
            ) => connection == id && device == peer && self.live() && other.live(),
            _ => false,
        }
    }

    pub(super) fn seat(&self) -> Option<String> {
        match self {
            Self::Local => None,
            Self::Remote { connection, .. } => Some(connection.to_string()),
        }
    }

    pub(super) fn present(&self, watchers: &[(String, String)]) -> bool {
        self.live()
            && self
                .seat()
                .is_none_or(|seat| watchers.iter().any(|(id, _)| *id == seat))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_control_cannot_be_given_away_by_a_spectator() {
        let local = Viewer::Local;
        let phone = Viewer::Remote {
            connection: Uuid::now_v7(),
            device: "phone".into(),
            lifetime: CancellationToken::new(),
        };
        let other = Viewer::Remote {
            connection: Uuid::now_v7(),
            device: "phone".into(),
            lifetime: CancellationToken::new(),
        };
        let watching = [(phone.seat().unwrap(), "Phone".into())];
        assert!(phone.present(&watching));
        assert!(!other.present(&watching));
        assert!(!phone.present(&[]));
        assert!(local.present(&[]));
        for next in [Phase::Human, Phase::Agent, Phase::Paused, Phase::Live] {
            assert!(!Viewer::may_change(
                Phase::Paused,
                Some(&local),
                next,
                Some(&phone)
            ));
            assert!(!Viewer::may_change(
                Phase::Human,
                Some(&local),
                next,
                Some(&phone)
            ));
            assert!(!Viewer::may_change(
                Phase::Human,
                Some(&phone),
                next,
                Some(&other)
            ));
        }
        for phase in [Phase::Starting, Phase::Pausing, Phase::Human] {
            assert!(Viewer::may_change(
                phase,
                Some(&phone),
                Phase::Human,
                Some(&local)
            ));
        }
        assert!(Viewer::may_change(
            Phase::Human,
            Some(&phone),
            Phase::Agent,
            Some(&phone)
        ));
        assert!(Viewer::may_change(
            Phase::Agent,
            None,
            Phase::Live,
            Some(&phone)
        ));
        assert!(Viewer::may_change(
            Phase::Human,
            Some(&phone),
            Phase::Live,
            Some(&phone)
        ));
        assert!(Viewer::may_change(
            Phase::Live,
            Some(&phone),
            Phase::Agent,
            Some(&phone)
        ));
        assert!(Viewer::may_change(
            Phase::Paused,
            None,
            Phase::Human,
            Some(&other)
        ));
        assert!(!Viewer::may_change(
            Phase::Stopping,
            None,
            Phase::Human,
            Some(&local)
        ));
    }
}
