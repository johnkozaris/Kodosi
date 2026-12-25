use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};

use crate::identity::{
    device_cert::{build_cert_for, build_self_cert},
    keys::DeviceKeys,
    signed_device_list::{DeviceListEntry, build_bootstrap_list, build_replacement_list},
    wire_codec::{MAX_SIGNED_DEVICE_LIST_BODY_LEN, Signed},
};

fn certificate(signed: Signed) -> CertificateEnvelope {
    CertificateEnvelope {
        certificate: BASE64.encode(signed.body_bytes),
        certificate_signature: BASE64.encode(signed.signature),
    }
}

fn list(signed: Signed) -> DeviceListEnvelope {
    DeviceListEnvelope {
        body: BASE64.encode(signed.body_bytes),
        signature: BASE64.encode(signed.signature),
    }
}

fn listed(bundle: &IdentityBundle) -> SignedDeviceList {
    let body = decode(&bundle.device_list.body, MAX_SIGNED_DEVICE_LIST_BODY_LEN);
    SignedDeviceList::parse_body(&body.unwrap()).unwrap()
}

fn entry(device: &DeviceKeys, by: &DeviceKeys) -> DeviceListEntry {
    DeviceListEntry {
        device_id: device.device_id.clone(),
        signer_device_id: by.device_id.clone(),
    }
}

/// The identity of a person whose only device is `first`.
pub(crate) fn started(
    user: &str,
    first: &DeviceKeys,
    at: u64,
    list_ends: Option<u64>,
) -> IdentityBundle {
    let (id, key) = (&first.device_id, first.signing_key());
    IdentityBundle {
        user_id: user.to_owned(),
        identity_incarnation_id: Uuid::now_v7(),
        device_list: list(build_bootstrap_list(user, id, key, at, list_ends).unwrap()),
        devices: vec![certificate(
            build_self_cert(user, id, "first", key, at, None).unwrap(),
        )],
        certificate_chain: vec![],
    }
}

/// A person whose first device is `a`. It approves `b`.
pub(crate) struct Fixture {
    root: tempfile::TempDir,
    pub(crate) user: String,
    pub(crate) a: DeviceKeys,
    pub(crate) b: DeviceKeys,
    cert_a: CertificateEnvelope,
    cert_b: CertificateEnvelope,
    pub(crate) bundle: IdentityBundle,
}

impl Fixture {
    pub(crate) fn new() -> Self {
        let user = Uuid::now_v7().to_string();
        let a = DeviceKeys::generate().unwrap();
        let b = DeviceKeys::generate().unwrap();
        let bundle = started(&user, &a, 1000, None);
        Self {
            root: tempfile::tempdir().unwrap(),
            cert_a: bundle.devices[0].clone(),
            cert_b: Self::approved(&user, &b, &a, 1100),
            user,
            a,
            b,
            bundle,
        }
    }

    fn approved(user: &str, device: &DeviceKeys, by: &DeviceKeys, at: u64) -> CertificateEnvelope {
        let (id, public) = (&device.device_id, device.signing_public());
        let (signer, key) = (&by.device_id, by.signing_key());
        certificate(build_cert_for(user, id, "added", public, signer, key, at, None).unwrap())
    }

    /// The list that `by` signs after the one of `previous`.
    fn followed(
        &self,
        previous: &IdentityBundle,
        entries: Vec<DeviceListEntry>,
        by: &DeviceKeys,
        at: u64,
    ) -> DeviceListEnvelope {
        let SignedDeviceList {
            generation,
            entries: known,
            ..
        } = listed(previous);
        let (user, id, key) = (&self.user, &by.device_id, by.signing_key());
        list(build_replacement_list(user, generation, &known, entries, id, key, at, None).unwrap())
    }

    fn pins(&self) -> Pins {
        Pins::load(self.root.path().join("pins.json")).unwrap()
    }

    fn pinned(&self, bundle: &IdentityBundle) -> Pins {
        let mut pins = self.pins();
        first_use(&mut pins, bundle).unwrap();
        pins
    }

    pub(crate) fn with_both(&self) -> IdentityBundle {
        let both = vec![entry(&self.a, &self.a), entry(&self.b, &self.a)];
        IdentityBundle {
            device_list: self.followed(&self.bundle, both, &self.a, 1100),
            devices: vec![self.cert_a.clone(), self.cert_b.clone()],
            ..self.bundle.clone()
        }
    }

    pub(crate) fn only_b(&self) -> IdentityBundle {
        let left = vec![entry(&self.b, &self.a)];
        IdentityBundle {
            device_list: self.followed(&self.with_both(), left, &self.b, 1200),
            devices: vec![self.cert_b.clone()],
            certificate_chain: vec![self.cert_a.clone()],
            ..self.bundle.clone()
        }
    }

    /// The new identity of the same account after a reset.
    fn again(&self) -> IdentityBundle {
        started(&self.user, &DeviceKeys::generate().unwrap(), 1500, None)
    }
}

fn first_use(pins: &mut Pins, bundle: &IdentityBundle) -> Result<VerifiedIdentity> {
    pins.verify(bundle, Anchor::Root(&bundle.root()?), 2000)
}

fn follows(pins: &mut Pins, bundle: &IdentityBundle) -> Result<VerifiedIdentity> {
    pins.verify(bundle, Anchor::Pinned, 2000)
}

#[test]
fn a_list_that_skipped_a_step_is_followed_and_gives_no_key_to_an_inactive_ancestor() {
    let fixture = Fixture::new();
    let removed = fixture.only_b();
    let mut pins = fixture.pinned(&fixture.bundle);
    let skipped = follows(&mut pins, &removed).unwrap();
    pins.forget(&fixture.user).unwrap();
    let at_first = first_use(&mut pins, &removed).unwrap();
    for verified in [skipped, at_first] {
        let devices = verified.devices.keys().collect::<Vec<_>>();
        assert_eq!(devices, [&fixture.b.device_id]);
    }
}

#[test]
fn revocation_and_generation_survive_reload() {
    let fixture = Fixture::new();
    let both = fixture.with_both();
    let removed = fixture.only_b();
    follows(&mut fixture.pinned(&both), &removed).unwrap();
    let mut pins = fixture.pins();
    let (user, a, b) = (&fixture.user, &fixture.a.device_id, &fixture.b.device_id);
    assert_eq!(pins.root(user), Some(removed.root().unwrap()));
    assert_eq!(
        pins.incarnation(user),
        Some(removed.identity_incarnation_id)
    );
    let readded = IdentityBundle {
        device_list: fixture.followed(&removed, listed(&both).entries, &fixture.b, 1300),
        devices: both.devices.clone(),
        certificate_chain: vec![],
        ..removed.clone()
    };
    for previous in [&fixture.bundle, &both, &readded] {
        for reload in [false, true] {
            if reload {
                pins = fixture.pins();
            }
            assert!(follows(&mut pins, previous).is_err());
            assert!(pins.is_revoked(user, a) && !pins.is_revoked(user, b));
            assert_eq!(pins.revoked(user), BTreeSet::from([a.clone()]));
            assert_eq!(pins.devices(user).collect::<Vec<_>>(), [b]);
            follows(&mut pins, &removed).unwrap();
        }
    }
}

#[test]
fn identity_replacement_and_same_generation_equivocation_fail_closed() {
    let fixture = Fixture::new();
    let mut pins = fixture.pinned(&fixture.bundle);
    let mut reincarnated = fixture.bundle.clone();
    reincarnated.identity_incarnation_id = Uuid::now_v7();
    assert!(first_use(&mut pins, &reincarnated).is_err());
    let equivocated = IdentityBundle {
        device_list: started(&fixture.user, &fixture.a, 1200, None).device_list,
        ..fixture.bundle.clone()
    };
    assert!(first_use(&mut pins, &equivocated).is_err());
    assert_eq!(follows(&mut pins, &fixture.bundle).unwrap().generation, 1);
}

#[test]
fn expired_pin_is_renewal_only_and_first_use_is_explicit() {
    let fixture = Fixture::new();
    let bundle = &started(&fixture.user, &fixture.a, 1000, Some(20_000));
    assert!(follows(&mut fixture.pins(), bundle).is_err());
    let renews = |pins: &mut Pins| {
        pins.verify_for_renewal(bundle, Anchor::Pinned, 30_000)
            .is_ok()
    };
    assert!(!renews(&mut fixture.pins()));
    let mut pins = fixture.pinned(bundle);
    assert!(pins.verify(bundle, Anchor::Pinned, 30_000).is_err());
    assert!(renews(&mut pins));
    let root = &bundle.root().unwrap();
    let mut nothing = Fixture::new().pins();
    let begun = nothing.verify_for_renewal(bundle, Anchor::Root(root), 30_000);
    assert!(
        begun.is_ok(),
        "a device comes back late to the account that it began"
    );
}

#[test]
fn a_device_knows_an_identity_that_it_began_only_while_it_is_alone_in_it() {
    let fixture = Fixture::new();
    let (a, b) = (&fixture.a, &fixture.b);
    let begun = |bundle: &IdentityBundle, id: &DeviceKeys, key: &DeviceKeys| {
        bundle.begun_by(&id.device_id, key.signing_public())
    };
    assert_eq!(begun(&fixture.bundle, a, a), fixture.bundle.root().ok());
    assert_eq!(begun(&fixture.bundle, b, b), None);
    assert_eq!(begun(&fixture.bundle, a, b), None);
    assert_eq!(begun(&fixture.bundle, b, a), None);
    assert_eq!(begun(&fixture.with_both(), a, a), None);
    assert_eq!(begun(&fixture.only_b(), b, b), None);
    let others = IdentityBundle {
        user_id: Uuid::now_v7().to_string(),
        ..fixture.bundle.clone()
    };
    assert_eq!(begun(&others, a, a), None);
}

#[test]
fn a_bundle_with_a_broken_a_foreign_or_a_second_root_is_refused_and_leaves_no_pin() {
    let fixture = Fixture::new();
    let mut broken = fixture.only_b();
    broken.certificate_chain[0].certificate_signature = BASE64.encode([0; 3309]);
    let mut foreign = fixture.only_b();
    foreign.user_id = Uuid::now_v7().to_string();
    let mut two_roots = fixture.again();
    two_roots.certificate_chain.push(fixture.cert_a.clone());
    assert!(two_roots.root().is_err());
    let root = fixture.bundle.root().unwrap();
    for (bundle, root) in [
        (&broken, &root),
        (&foreign, &root),
        (&two_roots, &root),
        (&fixture.bundle, &[7; 32]),
    ] {
        let mut pins = fixture.pins();
        assert!(pins.verify(bundle, Anchor::Root(root), 2000).is_err());
        assert!(!pins.contains(&bundle.user_id));
    }
}

#[test]
fn own_identity_replacement_needs_an_explicit_forget_before_first_use() {
    let fixture = Fixture::new();
    let mut pins = fixture.pinned(&fixture.bundle);
    let mut replaced = fixture.bundle.clone();
    replaced.identity_incarnation_id = Uuid::now_v7();
    assert!(!pins.own_identity_replaced(&fixture.bundle));
    assert!(pins.own_identity_replaced(&replaced));
    assert!(matches!(
        pins.verify_for_renewal(&replaced, Anchor::Pinned, 1500),
        Err(Error::Trust(_))
    ));
    pins.forget(&fixture.user).unwrap();
    assert!(!pins.contains(&fixture.user));
    first_use(&mut pins, &replaced).unwrap();
    let reloaded = fixture.pins();
    assert!(reloaded.contains(&fixture.user));
    assert!(!reloaded.own_identity_replaced(&replaced));
    assert!(reloaded.own_identity_replaced(&fixture.bundle));
}

#[test]
fn an_approved_new_identity_replaces_the_pin_of_the_old_identity() {
    let fixture = Fixture::new();
    let mut pins = fixture.pinned(&fixture.with_both());
    let again = fixture.again();
    let (old, new) = (fixture.bundle.root().unwrap(), again.root().unwrap());
    assert_ne!(old, new);
    assert!(follows(&mut pins, &again).is_err());
    assert!(pins.verify(&again, Anchor::Root(&old), 2000).is_err());
    assert_eq!(first_use(&mut pins, &again).unwrap().root, new);
    assert_eq!(follows(&mut fixture.pins(), &again).unwrap().root, new);
    assert!(follows(&mut fixture.pins(), &fixture.with_both()).is_err());
}

#[test]
fn a_removed_device_approves_nobody_and_nobody_whom_it_approved_signs_itself_in() {
    let fixture = Fixture::new();
    let added = DeviceKeys::generate().unwrap();
    let approved = |by| Fixture::approved(&fixture.user, &added, by, 1300);

    let both = fixture.with_both();
    let removed = fixture.only_b();
    let mut pins = fixture.pinned(&both);
    follows(&mut pins, &removed).unwrap();
    for (approver, takes) in [(&fixture.a, false), (&fixture.b, true)] {
        let entries = vec![entry(&fixture.b, &fixture.a), entry(&added, approver)];
        let bundle = IdentityBundle {
            device_list: fixture.followed(&removed, entries, &fixture.b, 1300),
            devices: vec![fixture.cert_b.clone(), approved(approver)],
            ..removed.clone()
        };
        assert_eq!(follows(&mut pins, &bundle).is_ok(), takes);
    }

    let only_a = vec![entry(&fixture.a, &fixture.a)];
    let removed = IdentityBundle {
        device_list: fixture.followed(&both, only_a, &fixture.a, 1200),
        ..fixture.bundle.clone()
    };
    let entries = vec![entry(&fixture.a, &fixture.a), entry(&added, &fixture.b)];
    let already_in = IdentityBundle {
        device_list: fixture.followed(&removed, entries.clone(), &fixture.a, 1250),
        ..removed.clone()
    };
    let signed_by_the_added = IdentityBundle {
        device_list: fixture.followed(&already_in, entries, &added, 1300),
        devices: vec![fixture.cert_a.clone(), approved(&fixture.b)],
        certificate_chain: vec![fixture.cert_b.clone()],
        ..removed.clone()
    };
    for knows_the_removal in [false, true] {
        pins.forget(&fixture.user).unwrap();
        first_use(&mut pins, &both).unwrap();
        if knows_the_removal {
            follows(&mut pins, &removed).unwrap();
        }
        let enters = follows(&mut pins, &signed_by_the_added).is_ok();
        assert_eq!(enters, !knows_the_removal);
    }
}

fn trusted_at(bundle: &IdentityBundle, now: u64) -> bool {
    Pins::historical(bundle, &bundle.root().unwrap(), now, None).is_ok()
}

#[test]
fn a_list_or_certificate_dated_ahead_of_the_clock_or_before_its_signer_is_refused() {
    const DATED: u64 = 10_000_000;
    let fixture = Fixture::new();
    let (user, a) = (&fixture.user, &fixture.a);
    let ahead = started(user, a, DATED, None);
    let dated_list = IdentityBundle {
        device_list: ahead.device_list,
        ..fixture.bundle.clone()
    };
    let dated_certificate = IdentityBundle {
        devices: ahead.devices,
        ..fixture.bundle.clone()
    };
    for dated in [dated_list, dated_certificate] {
        assert!(trusted_at(&dated, DATED - 2 * 60_000));
        assert!(!trusted_at(&dated, DATED - 60 * 60_000));
    }
    let backdated = IdentityBundle {
        devices: vec![
            fixture.cert_a.clone(),
            Fixture::approved(user, &fixture.b, a, 900),
        ],
        ..fixture.with_both()
    };
    assert!(trusted_at(&fixture.with_both(), 2000));
    assert!(!trusted_at(&backdated, 2000));
}

#[test]
fn a_certificate_is_refused_from_its_end_and_so_is_one_that_its_signer_signed_after_the_signer_s_end()
 {
    let fixture = Fixture::new();
    let (user, a) = (&fixture.user, &fixture.a);
    let first_until = |end| {
        certificate(
            build_self_cert(user, &a.device_id, "a", a.signing_key(), 1000, Some(end)).unwrap(),
        )
    };
    let ends = IdentityBundle {
        devices: vec![first_until(5_000)],
        ..fixture.bundle.clone()
    };
    assert!(trusted_at(&ends, 4_999));
    assert!(!trusted_at(&ends, 5_000));

    let signed_while_first_until = |end| IdentityBundle {
        devices: vec![first_until(end), fixture.cert_b.clone()],
        ..fixture.with_both()
    };
    assert!(trusted_at(&signed_while_first_until(1_101), 1_050));
    assert!(!trusted_at(&signed_while_first_until(1_100), 1_050));
}

#[test]
fn a_newer_device_list_is_refused_unless_it_was_issued_after_the_list_that_this_device_holds() {
    let fixture = Fixture::new();
    let mut pins = fixture.pinned(&fixture.bundle);
    let both = fixture.with_both();
    let not_later = IdentityBundle {
        device_list: fixture.followed(&fixture.bundle, listed(&both).entries, &fixture.a, 1000),
        ..both.clone()
    };
    assert!(follows(&mut pins, &not_later).is_err());
    assert_eq!(follows(&mut pins, &both).unwrap().generation, 2);
}

#[test]
fn trust_that_this_device_cannot_read_is_an_error_and_not_empty_trust() {
    let folder = tempfile::tempdir().unwrap();
    assert!(Pins::load(folder.path().to_owned()).is_err());
}

#[cfg(feature = "host")]
#[test]
fn kodosi_screen_tells_apart_accounts_whose_server_and_id_join_to_the_same_text() {
    let root = [7; 32];
    assert_ne!(
        owner_key("https://auth.example.org/a", "bc", &root),
        owner_key("https://auth.example.org/ab", "c", &root)
    );
    assert_ne!(
        owner_key("https://auth.example.org", "maya", &root),
        owner_key("https://auth.example.org", "maya", &[8; 32])
    );
}
