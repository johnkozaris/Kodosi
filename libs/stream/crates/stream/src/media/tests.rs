use std::time::Instant;

use super::{
    receive::{MOST_FRAMES, MOST_HELD, QUIET, Report},
    send::{LOSSY_FOR, PACKET_BYTES, Protection, RECENT_LOSS, entries, shard_capacity},
    *,
};

const DATAGRAM: usize = 1162;
const RTT: Duration = Duration::from_millis(20);
const ROOM: usize = 1162;
const FAST: Link = Link {
    rtt: RTT,
    pacing: 100_000_000,
    ahead: 0,
};

fn message(id: u32, bytes: usize, key: bool) -> Vec<u8> {
    let mut message = vec![viewer::FRAME];
    message.extend(id.to_be_bytes());
    message.extend([u8::from(key), 0]);
    message.extend((0..bytes).map(|byte| u8::try_from(byte % 251).unwrap()));
    message
}

fn after(now: Instant, millis: u64) -> Instant {
    now + Duration::from_millis(millis)
}

fn drain(packer: &mut Packer, now: Instant) -> Vec<Bytes> {
    let mut shards = Vec::new();
    while let Some(shard) = packer.next(now) {
        packer.sent(now);
        shards.push(shard);
    }
    shards
}

fn pack(packer: &mut Packer, message: &[u8], now: Instant) -> Vec<Bytes> {
    packer.pack(message, DATAGRAM, FAST, now);
    drain(packer, now)
}

fn states(report: &[u8], state: u8) -> Vec<u16> {
    entries(report)
        .iter()
        .filter(|entry| entry.state == state)
        .map(|entry| entry.frame)
        .collect()
}

#[test]
fn shuffled_and_duplicated_shards_deliver_exactly_one_whole_frame() {
    let now = Instant::now();
    let header = message(1, 0, true).len();
    for count in 1..=6 {
        let boundary = count * shard_capacity(DATAGRAM);
        for length in boundary - 1..=boundary + 1 {
            let sent = message(1, length - header, true);
            let shards = pack(&mut Packer::new(7), &sent, now);
            assert!(shards.iter().all(|shard| shard.len() <= DATAGRAM));
            for cut in 0..shards.len() {
                let mut unpacker = Unpacker::new(7);
                let mut handed = Vec::new();
                for shard in shards[cut..].iter().chain(&shards[..cut]).rev() {
                    handed.extend(unpacker.shard(shard, now));
                    handed.extend(unpacker.shard(shard, now));
                }
                assert_eq!(handed, [sent.as_slice()], "length {length}, cut {cut}");
                if length <= shard_capacity(DATAGRAM) {
                    assert_eq!(handed[0].as_ptr(), shards[0][SHARD_HEADER..].as_ptr());
                }
            }
        }
    }
}

#[test]
fn recovery_padding_does_not_grow_the_finished_picture() {
    let now = Instant::now();
    let link = Link {
        rtt: LEAST_WAIT,
        ..FAST
    };
    let sent = message(81, 131_066, false);
    let mut sender = Packer::new(1);
    sender.pack(&sent, DATAGRAM, link, now);
    let packets = drain(&mut sender, now);
    let originals = usize::from(Header::read(&packets[0]).unwrap().0.originals);
    assert!(packets.len() > originals);
    for omitted in [None, Some(0), Some(originals - 1)] {
        let mut receiver = Unpacker::new(1);
        let mut pictures = packets
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != omitted)
            .flat_map(|(_, p)| receiver.shard(p, now));
        let frame = pictures.next().unwrap();
        assert!(pictures.next().is_none());
        assert_eq!(frame.as_ref(), sent);
        assert_eq!(frame.try_into_mut().unwrap().capacity(), sent.len());
    }
}

#[test]
fn a_large_update_on_a_long_path_recovers_first_loss_before_a_round_trip() {
    let now = Instant::now();
    let long = Link {
        rtt: Duration::from_millis(120),
        ..FAST
    };
    let sent = message(2, 42_000, false);
    let mut packer = Packer::new(1);
    packer.pack(&sent, DATAGRAM, long, now);
    let shards = drain(&mut packer, now);
    let mut viewer = Unpacker::new(1);
    let received: Vec<_> = shards
        .iter()
        .skip(2)
        .flat_map(|shard| viewer.shard(shard, now))
        .collect();
    assert_eq!(received, [sent.as_slice()]);
    let protection = Protection::default();
    assert_eq!(protection.parity(37, 1200, long, 0, now), 3);
    assert_eq!(protection.parity(37, 1200, FAST, 0, now), 0);
    assert_eq!(protection.parity(37, 1200, long, 300_000, now), 0);
    assert_eq!(protection.parity(3, 1200, long, 0, now), 0);
}

#[test]
fn medium_updates_only_keep_protection_after_loss_when_the_link_has_room() {
    let now = Instant::now();
    let mut protection = Protection::default();
    let long = Link {
        rtt: Duration::from_millis(120),
        pacing: 16_000_000,
        ahead: 0,
    };
    let thin = Link {
        pacing: 8_000_000,
        ..long
    };
    assert_eq!(protection.parity(10, 1200, long, 0, now), 0);
    protection.lost(0.02, now);
    let quiet = now + LOSSY_FOR;
    assert_eq!(protection.parity(10, 1200, long, 0, quiet), 1);
    assert_eq!(protection.parity(9, 1200, long, 0, quiet), 0);
    assert_eq!(protection.parity(10, 1200, thin, 0, quiet), 0);
    assert_eq!(protection.parity(10, 1200, long, 4000, quiet), 0);
    assert_eq!(protection.parity(10, 1200, FAST, 0, quiet), 0);
    assert_eq!(protection.parity(10, 1200, long, 0, quiet + RECENT_LOSS), 0);
}

#[test]
fn finished_reports_split_at_the_wire_count_limit_and_wrap_the_frame_number() {
    let mut viewer = Unpacker::new(1);
    let now = Instant::now();
    for frame in 65_281..=65_536 {
        viewer.finished.push_back((frame, COMPLETE));
    }
    let first = viewer.tick(now, RTT, 2048).1.unwrap();
    assert_eq!(
        states(&first, COMPLETE),
        (65_281..=u16::MAX).collect::<Vec<_>>()
    );
    let last = viewer.tick(now, RTT, 2048).1.unwrap();
    assert_eq!(states(&last, COMPLETE), [0]);
    assert!(viewer.idle());
}

#[test]
fn a_short_interior_piece_cannot_complete_a_truncated_picture() {
    let now = Instant::now();
    let mut packer = Packer::new(1);
    let sent = message(3, 4200, false);
    let shards = pack(&mut packer, &sent, now);
    let mut viewer = Unpacker::new(1);
    assert!(
        viewer
            .shard(&shards[0].slice(..SHARD_HEADER + 1), now)
            .is_empty()
    );
    for shard in &shards[1..] {
        assert!(viewer.shard(shard, now).is_empty());
    }
    assert_eq!(viewer.shard(&shards[0], now), [sent.as_slice()]);
}

#[test]
fn after_a_loss_parity_restores_a_lost_shard_without_a_resend() {
    let now = Instant::now();
    let mut packer = Packer::new(1);
    let mut unpacker = Unpacker::new(1);
    let first = pack(&mut packer, &message(1, 4000, true), now);
    unpacker.shard(&first[0], now);
    let (_, report) = unpacker.tick(after(now, 5), RTT, ROOM);
    packer.report(&report.unwrap(), after(now, 45), RTT);
    drain(&mut packer, after(now, 45));

    let sent = message(2, 4000, false);
    let shards = pack(&mut packer, &sent, after(now, 46));
    let originals = usize::from(Header::read(&shards[0]).unwrap().0.originals);
    assert!(
        shards.len() > originals,
        "the frame carries parity after a loss"
    );
    for lost in 0..shards.len() {
        let mut unpacker = Unpacker::new(1);
        let handed: Vec<_> = shards
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != lost)
            .flat_map(|(_, shard)| unpacker.shard(shard, now))
            .collect();
        assert_eq!(handed, [sent.as_slice()], "lost shard {lost}");
    }
}

#[test]
fn a_full_report_does_not_request_shards_received_before_the_next_tick() {
    let now = Instant::now();
    let mut packer = Packer::new(1);
    let mut viewer = Unpacker::new(1);
    let one = pack(&mut packer, &message(1, 100, true), now);
    let two = pack(&mut packer, &message(2, 2000, false), now);
    viewer.shard(&one[0], now);
    viewer.shard(&two[0], now);
    let room = REPORT_HEADER + ENTRY_HEADER;
    let (_, report) = viewer.tick(now + QUIET, RTT, room);
    assert_eq!(states(&report.unwrap(), COMPLETE), [0]);

    viewer.shard(&two[1], after(now, 4));
    let (_, report) = viewer.tick(after(now, 5), RTT, room + 2);
    let report = report.unwrap();
    assert_eq!(states(&report, COMPLETE), [1]);
    assert!(states(&report, MISSING).is_empty());
    assert!(viewer.idle());
}

#[test]
fn a_slow_link_does_not_request_a_packet_before_its_usual_arrival() {
    let now = Instant::now();
    let mut packer = Packer::new(1);
    let mut viewer = Unpacker::new(1);
    let rtt = Duration::from_millis(8);
    let picture = message(1, 3000, true);
    let shards = pack(&mut packer, &picture, now);
    viewer.shard(&shards[0], now);
    viewer.shard(&shards[1], after(now, 19));
    assert!(viewer.tick(after(now, 35), rtt, ROOM).1.is_none());
    assert_eq!(viewer.shard(&shards[2], after(now, 38)), [picture]);
}

#[test]
fn a_repair_has_time_to_cross_a_low_bandwidth_link() {
    let now = Instant::now();
    let mut packer = Packer::new(1);
    let mut viewer = Unpacker::new(1);
    let rtt = Duration::from_millis(8);
    let transit = Duration::from_millis(19);
    let picture = message(1, 4000, true);
    let shards = pack(&mut packer, &picture, now);
    viewer.shard(&shards[0], now);
    viewer.shard(&shards[1], now + transit);
    let last = now + transit * 2;
    viewer.shard(&shards[2], last);
    let ask = last + REPORT_EVERY * 4;
    let (_, report) = viewer.tick(ask, rtt, ROOM);
    let report = report.unwrap();
    assert_eq!(states(&report, MISSING), [0]);
    packer.report(&report, ask + rtt / 2, rtt);
    let repair = drain(&mut packer, ask + rtt / 2);
    assert_eq!(repair, [shards[3].clone()]);
    let arrives = ask + rtt + transit;
    for tick in 1..=5 {
        let (_, report) = viewer.tick(ask + REPORT_EVERY * tick, rtt, ROOM);
        assert!(report.is_none_or(|report| states(&report, LOST).is_empty()));
    }
    assert_eq!(viewer.shard(&repair[0], arrives), [picture]);
}

#[test]
fn a_slow_previous_picture_leaves_time_to_repair_the_final_picture() {
    let now = Instant::now();
    let mut packer = Packer::new(1);
    let mut viewer = Unpacker::new(1);
    let rtt = Duration::from_millis(8);
    let first = pack(&mut packer, &message(1, 2000, true), now);
    viewer.shard(&first[0], now);
    viewer.shard(&first[1], after(now, 15));
    let (_, report) = viewer.tick(after(now, 20), rtt, ROOM);
    packer.report(&report.unwrap(), after(now, 24), rtt);

    let last = message(2, 2000, false);
    let sent = after(now, 1000);
    let shards = pack(&mut packer, &last, sent);
    let received = sent + rtt / 2;
    viewer.shard(&shards[0], received);
    for step in 1..=7 {
        let tick = received + REPORT_EVERY * step;
        let Some(report) = viewer.tick(tick, rtt, ROOM).1 else {
            continue;
        };
        assert_eq!(states(&report, MISSING), [1]);
        assert!(tick + rtt < received + frame_wait(rtt));
        packer.report(&report, tick + rtt / 2, rtt);
        let resent = drain(&mut packer, tick + rtt / 2);
        assert_eq!(resent, [shards[1].clone()]);
        assert_eq!(viewer.shard(&resent[0], tick + rtt), [last]);
        return;
    }
    panic!("no repair request before the picture expired");
}

#[test]
fn a_missing_shard_is_asked_for_when_it_first_fits() {
    let now = Instant::now();
    let mut packer = Packer::new(1);
    let mut viewer = Unpacker::new(1);
    let two = pack(&mut packer, &message(1, 2000, true), now);
    viewer.shard(&two[0], now);
    let room = REPORT_HEADER + ENTRY_HEADER;
    assert!(viewer.tick(now + QUIET, RTT, room).1.is_none());
    let (_, report) = viewer.tick(after(now, 4), RTT, room + 2);
    let entries = entries(&report.unwrap());
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].indices, [1]);
    assert!(viewer.tick(after(now, 5), RTT, ROOM).1.is_none());
}

#[test]
fn a_new_keyframe_releases_the_bytes_of_superseded_frames_but_preserves_loss_accounting() {
    let now = Instant::now();
    let mut packer = Packer::new(1);
    let sent = message(1, 120_000, false);
    packer.pack(&sent, DATAGRAM, FAST, now);
    packer.sent(now);
    packer.pack(&message(2, 32, true), DATAGRAM, FAST, now);
    assert_eq!(packer.frames[0].shards.capacity(), 0);
    assert_eq!(packer.frames[0].sent_at.capacity(), 0);
    packer.resend(0, &[0], now + RTT, RTT);
    assert!(packer.again.is_empty());
    assert_eq!(packer.end(), [1, 2]);
}

#[test]
fn repeated_requests_queue_each_shard_once_in_requested_order() {
    let now = Instant::now();
    let mut packer = Packer::new(1);
    let shards = pack(&mut packer, &message(1, 12_000, true), now);
    let at = now + RTT;
    packer.resend(0, &[3, 3, 1, usize::MAX], at, RTT);
    packer.resend(0, &[], at, RTT);
    packer.resend(0, &[0, 1], at, RTT);
    let mut expected = vec![shards[3].clone(), shards[1].clone()];
    expected.extend(
        shards
            .iter()
            .enumerate()
            .filter(|(i, _)| ![1, 3].contains(i))
            .map(|(_, shard)| shard.clone()),
    );
    assert_eq!(
        packer.waiting_bytes(),
        shards
            .iter()
            .map(|shard| shard.len() + PACKET_BYTES)
            .sum::<usize>()
    );
    assert_eq!(drain(&mut packer, at), expected);
    assert_eq!(packer.waiting_bytes(), 0);
    packer.resend(0, &[], at, RTT);
    assert!(packer.next(at).is_none());
    packer.resend(0, &[], at + RTT, RTT);
    assert_eq!(drain(&mut packer, at + RTT), shards);
}

#[test]
fn confirmed_loss_stops_already_queued_repairs_of_dependent_pictures() {
    let now = Instant::now();
    let at = now + RTT;
    let mut packer = Packer::new(1);
    packer.next = u16::MAX - 1;
    let first = pack(&mut packer, &message(u32::MAX - 1, 4500, true), now);
    pack(&mut packer, &message(u32::MAX, 4000, false), now);
    pack(&mut packer, &message(0, 120_000, false), now);
    packer.pack(&message(1, 55_000, false), DATAGRAM, FAST, now);
    packer.resend(0, &[1], at, RTT);
    packer.resend(2, &[], at, RTT);
    let mut report = Report::new(1, ROOM);
    assert!(report.add(u64::from(u16::MAX), LOST, None));
    let loss = report.finish().unwrap();
    packer.report(&loss, at, RTT);
    packer.report(&loss, at, RTT);
    let sent = drain(&mut packer, at);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0], first[1]);
    assert_eq!(packer.lost(), [u32::MAX, 1]);
    let mut arrived = Report::new(1, ROOM);
    assert!(arrived.add(0, COMPLETE, None));
    packer.report(&arrived.finish().unwrap(), at, RTT);
    assert!(packer.lost().is_empty());
    assert_eq!(packer.end(), [u32::MAX - 1]);
}

#[test]
fn a_request_beside_a_loss_only_retries_pictures_outside_the_broken_chain() {
    let now = Instant::now();
    let mut packer = Packer::new(1);
    let mut viewer = Unpacker::new(1);
    let key = pack(&mut packer, &message(1, 1900, true), now);
    let dependent = pack(&mut packer, &message(2, 1900, false), now);
    let later = pack(&mut packer, &message(4, 1900, false), now);
    viewer.shard(&key[0], now);
    let at = now + frame_wait(RTT);
    viewer.shard(&dependent[0], at);
    viewer.shard(&later[0], at);
    let (_, report) = viewer.tick(at + QUIET, RTT, ROOM);
    let report = report.unwrap();
    assert_eq!(states(&report, LOST), [0]);
    assert_eq!(states(&report, MISSING), [1, 2]);
    packer.report(&report, at + RTT, RTT);
    assert_eq!(packer.lost(), [1]);
    assert_eq!(drain(&mut packer, at + RTT), [later[1].clone()]);
    let (_, report) = viewer.tick(at + 2 * frame_wait(RTT), RTT, ROOM);
    packer.report(&report.unwrap(), at + 3 * frame_wait(RTT), RTT);
    assert_eq!(packer.lost(), [2, 4]);
}

#[test]
fn cancelling_only_parity_keeps_the_original_delivery_accounting() {
    let now = Instant::now();
    let mut packer = Packer::new(1);
    pack(&mut packer, &message(1, 100, true), now);
    let link = Link {
        rtt: LEAST_WAIT,
        ..FAST
    };
    packer.pack(&message(2, 40_000, false), DATAGRAM, link, now);
    let parity = packer.frames[1].recoveries;
    assert!(parity > 0);
    for _ in 0..packer.frames[1].shards.len() - parity {
        packer.sent(now);
    }
    assert_eq!(packer.frames[1].unsent().len(), parity);

    let mut report = Report::new(1, ROOM);
    assert!(report.add(0, LOST, None));
    assert!(report.add(1, COMPLETE, None));
    packer.report(&report.finish().unwrap(), now + link.rtt, link.rtt);
    assert_eq!(packer.lost(), [1]);
    assert!(packer.frames.is_empty());
}

#[test]
fn a_late_loss_does_not_discard_a_new_key_or_anchor_and_its_deltas() {
    for flag in [frame::KEY, frame::ANCHOR] {
        let now = Instant::now();
        let mut packer = Packer::new(1);
        pack(&mut packer, &message(1, 4500, true), now);
        pack(&mut packer, &message(2, 1400, false), now);
        let mut refresh = message(3, 6000, false);
        refresh[5] = flag;
        let shards = pack(&mut packer, &refresh, now);
        let delta = message(4, 512, false);
        packer.pack(&delta, DATAGRAM, FAST, now + RTT);
        packer.resend(2, &[2], now + RTT, RTT);
        let mut report = Report::new(1, ROOM);
        assert!(report.add(1, LOST, None));
        packer.report(&report.finish().unwrap(), now + RTT, RTT);
        let sent = drain(&mut packer, now + RTT);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0], shards[2]);
        assert_eq!(&sent[1][SHARD_HEADER..], delta);
        assert_eq!(packer.lost(), [2]);
    }
}

#[test]
fn settling_one_frame_keeps_the_next_frames_retries() {
    let now = Instant::now();
    let mut packer = Packer::new(1);
    let first = pack(&mut packer, &message(1, 5000, true), now);
    let second = pack(&mut packer, &message(2, 4000, false), now);
    let at = now + RTT;
    packer.resend(0, &[], at, RTT);
    packer.resend(1, &[1], at, RTT);
    assert_eq!(packer.next(at), Some(first[0].clone()));
    packer.sent(at);
    packer.settle(0);
    assert_eq!(drain(&mut packer, at), [second[1].clone()]);
    assert_eq!(packer.end(), [2]);
}

#[test]
fn retrying_the_first_shard_does_not_extend_the_viewer_deadline() {
    let now = Instant::now();
    let mut packer = Packer::new(1);
    pack(&mut packer, &message(1, 4000, true), now);
    for attempt in 1..40 {
        let at = after(now, attempt * 100);
        packer.resend(0, &[0], at, RTT);
        assert_eq!(drain(&mut packer, at).len(), 1);
    }
    let last = now + LONGEST_FRAME - RTT;
    packer.resend(0, &[0], last, RTT);
    assert!(packer.next(last).is_some());
    assert!(packer.next(last + RTT / 2).is_none());
    packer.resend(0, &[0], now + LONGEST_FRAME, RTT);
    assert!(packer.next(now + LONGEST_FRAME).is_none());
}

#[test]
fn a_late_request_cannot_send_a_forgotten_frame() {
    let now = Instant::now();
    let mut packer = Packer::new(1);
    pack(&mut packer, &message(1, 4000, true), now);
    let expiry = packer.frames[0].forget_at();
    packer.resend(0, &[], expiry - RTT / 2, RTT);
    assert!(packer.next(expiry).is_none());
    assert_eq!(packer.lost(), [1]);
    assert!(packer.again.is_empty());
}

#[test]
fn retries_stop_when_the_remaining_originals_expire() {
    let now = Instant::now();
    let mut packer = Packer::new(1);
    packer.pack(&message(1, 4000, true), DATAGRAM, FAST, now);
    packer.sent(now);
    let deadline = packer.frames[0].deadline;
    packer.pack(&message(2, 4000, false), DATAGRAM, FAST, now + RTT);
    packer.resend(0, &[], deadline - RTT / 2, RTT);
    assert!(packer.next(deadline).is_none());
    assert_eq!(packer.lost(), [1, 2]);
    assert!(packer.end().is_empty());
}

#[test]
fn a_missing_shard_comes_again_while_its_frame_has_time() {
    let now = Instant::now();
    let mut packer = Packer::new(2);
    let mut unpacker = Unpacker::new(2);
    let sent = message(1, 3000, true);
    let shards = pack(&mut packer, &sent, now);
    for shard in shards.iter().skip(1) {
        assert_eq!(unpacker.shard(shard, now), Vec::<Bytes>::new());
    }
    let (handed, report) = unpacker.tick(now + QUIET, RTT, ROOM);
    assert_eq!(handed, Vec::<Bytes>::new());
    packer.report(&report.unwrap(), now + RTT, RTT);
    let again = drain(&mut packer, now + RTT);
    assert_eq!(again, vec![shards[0].clone()]);
    assert_eq!(
        unpacker.shard(&again[0], now + RTT),
        vec![Bytes::from(sent)]
    );
}

#[test]
fn a_frame_that_stops_coming_is_given_up_and_a_keyframe_passes_it() {
    let now = Instant::now();
    let mut packer = Packer::new(3);
    let mut unpacker = Unpacker::new(3);
    let stuck = pack(&mut packer, &message(1, 3000, true), now);
    unpacker.shard(&stuck[1], now);
    let delta = pack(&mut packer, &message(2, 100, false), now);
    assert!(
        unpacker.shard(&delta[0], now).is_empty(),
        "a delta waits for the frame before it"
    );
    let key = message(3, 100, true);
    let starts = pack(&mut packer, &key, now);
    assert_eq!(unpacker.shard(&starts[0], now), vec![Bytes::from(key)]);

    let late = pack(&mut packer, &message(4, 3000, false), now);
    unpacker.shard(&late[0], now);
    let after = message(5, 100, false);
    let next = pack(&mut packer, &after, now);
    unpacker.shard(&next[0], now);
    let (handed, report) = unpacker.tick(now + frame_wait(RTT) * 2, RTT, ROOM);
    assert_eq!(handed, vec![Bytes::from(after)]);
    assert_ne!(states(&report.unwrap(), LOST), Vec::<u16>::new());
}

#[test]
fn a_restart_only_reports_partial_pictures_and_keeps_recent_receipts() {
    let mut packer = Packer::new(1);
    let mut viewer = Unpacker::new(1);
    let now = Instant::now();
    let first = pack(&mut packer, &message(1, 3000, true), now);
    viewer.shard(&first[0], now);
    pack(&mut packer, &message(2, 100, false), now);
    let restart = pack(&mut packer, &message(3, 100, true), now);
    viewer.shard(&restart[0], now);
    let report = viewer.tick(now, RTT, ROOM).1.unwrap();
    assert_eq!(states(&report, COMPLETE), [2]);
    assert_eq!(states(&report, LOST), [0]);
    for id in 4..=800 {
        let whole = pack(&mut packer, &message(id, 100, true), now);
        viewer.shard(&whole[0], now);
    }
    assert!(viewer.finished.len() <= MOST_FRAMES as usize);
    assert_eq!(viewer.finished.back().map(|(id, _)| *id as u16), Some(799));
}

#[test]
fn a_stream_that_starts_over_hands_on_what_was_whole_and_gives_up_the_rest() {
    let now = Instant::now();
    let mut packer = Packer::new(1);
    let mut unpacker = Unpacker::new(1);
    let stuck = pack(&mut packer, &message(1, 3000, false), now);
    unpacker.shard(&stuck[0], now);
    let whole = message(2, 100, false);
    let shards = pack(&mut packer, &whole, now);
    assert_eq!(unpacker.shard(&shards[0], now), Vec::<Bytes>::new());
    for id in 3..600 {
        pack(&mut packer, &message(id, 100, false), now);
    }
    let later = message(600, 100, true);
    let starts = pack(&mut packer, &later, now);
    assert_eq!(
        unpacker.shard(&starts[0], now),
        vec![Bytes::from(whole), Bytes::from(later)]
    );
    let (_, report) = unpacker.tick(now, RTT, ROOM);
    assert_eq!(states(&report.unwrap(), LOST), [0]);
}

fn crafted(frame: u16, originals: u16, recoveries: u16, length: u32, body: usize) -> Bytes {
    let mut datagram = vec![SHARD];
    datagram.extend(1u16.to_be_bytes());
    datagram.extend(frame.to_be_bytes());
    datagram.extend(0u16.to_be_bytes());
    datagram.extend(originals.to_be_bytes());
    datagram.extend(recoveries.to_be_bytes());
    datagram.extend(length.to_be_bytes());
    datagram.extend(std::iter::repeat_n(0u8, body));
    datagram.into()
}

#[test]
fn a_crafted_shard_neither_ends_the_viewer_nor_takes_its_memory() {
    let now = Instant::now();
    let mut unpacker = Unpacker::new(1);
    let overflowing = crafted(0, 40_000, 40_000, 100, 100);
    assert_eq!(unpacker.shard(&overflowing, now), Vec::<Bytes>::new());
    for (frame, originals, recoveries, length, body) in [
        (1, 32_767, 32_767, 100, 2),
        (2, 2, 0, 100, 100),
        (3, 1, 0, u32::MAX, 2),
    ] {
        unpacker.shard(&crafted(frame, originals, recoveries, length, body), now);
    }
    assert_eq!(unpacker.held, 0);
    for frame in 10..500 {
        unpacker.shard(&crafted(frame, 16_000, 16_000, 8_000_000, 500), now);
    }
    assert!(
        unpacker.held > 0 && unpacker.held <= MOST_HELD,
        "{}",
        unpacker.held
    );
    assert!(unpacker.frames.len() < 40);
}
