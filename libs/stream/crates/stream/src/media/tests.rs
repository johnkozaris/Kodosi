use std::time::Instant;

use super::{
    receive::MOST_HELD,
    send::{entries, shard_capacity},
    *,
};

const DATAGRAM: usize = 1162;
const RTT: Duration = Duration::from_millis(20);

fn message(id: u32, bytes: usize, key: bool) -> Vec<u8> {
    let mut message = vec![viewer::FRAME];
    message.extend(id.to_be_bytes());
    message.extend([u8::from(key), 0]);
    message.extend((0..bytes).map(|byte| u8::try_from(byte % 251).unwrap()));
    message
}

fn pack(packer: &mut Packer, message: &[u8], now: Instant) -> Vec<Bytes> {
    let fast = Link {
        rtt: RTT,
        pacing: 100_000_000,
        ahead: 0,
    };
    packer.pack(message, DATAGRAM, fast, now);
    let mut shards = Vec::new();
    while let Some(shard) = packer.next(now) {
        packer.sent(now);
        shards.push(shard);
    }
    shards
}

fn complete(report: &[u8]) -> Vec<u16> {
    let entries = entries(report);
    assert!(entries.iter().all(|entry| entry.state == COMPLETE));
    entries.iter().map(|entry| entry.frame).collect()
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
fn finished_reports_split_at_the_wire_count_limit_and_wrap_the_frame_number() {
    let mut viewer = Unpacker::new(1);
    let now = Instant::now();
    for frame in 65_281..=65_536 {
        viewer.finished.push_back((frame, COMPLETE));
    }
    let first = viewer.tick(now, RTT, 2048).1.unwrap();
    assert_eq!(complete(&first), (65_281..=u16::MAX).collect::<Vec<_>>());
    let last = viewer.tick(now, RTT, 2048).1.unwrap();
    assert_eq!(complete(&last), [0]);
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
}
