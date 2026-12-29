//! Packs the output of a terminal and the messages of a pipe, and unpacks them with an end to their size.

use std::cell::RefCell;

use flate2::{Decompress, FlushDecompress, Status};
#[cfg(any(feature = "host", test))]
use libdeflater::{CompressionLvl, Compressor};

use super::{Result, invalid};

/// What is shorter goes as it is.
#[cfg(any(feature = "host", test))]
pub(super) const PACK_FROM: usize = 256;

#[cfg(any(feature = "host", test))]
pub(super) fn pack_output(input: &[u8], output: &mut [u8]) -> Result<Option<usize>> {
    use libdeflater::CompressionError;

    thread_local! {
        static OUTPUT: RefCell<Option<Compressor>> = const { RefCell::new(None) };
    }
    let level = CompressionLvl::new(4).map_err(|_| invalid("Invalid output compression level."))?;
    let result = OUTPUT.with_borrow_mut(|slot| {
        slot.get_or_insert_with(|| Compressor::new(level))
            .deflate_compress(input, output)
    });
    match result {
        Ok(size) => Ok(Some(size)),
        Err(CompressionError::InsufficientSpace) => Ok(None),
    }
}

/// The body packed, when that makes it smaller.
#[cfg(any(feature = "host", test))]
pub(crate) fn smaller(body: &[u8]) -> Option<Vec<u8>> {
    if body.len() < PACK_FROM {
        return None;
    }
    let mut packed = vec![0; body.len() - 1];
    let size = pack_output(body, &mut packed).ok()??;
    packed.truncate(size);
    Some(packed)
}

/// A phone has no packer.
#[cfg(not(any(feature = "host", test)))]
pub(crate) const fn smaller(_: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(any(feature = "host", test))]
pub(crate) fn pack(body: &[u8]) -> Result<Vec<u8>> {
    let mut compressor = Compressor::new(CompressionLvl::default());
    let mut packed = vec![0; compressor.deflate_compress_bound(body.len())];
    let size = compressor
        .deflate_compress(body, &mut packed)
        .map_err(|_| invalid("Terminal data could not be packed."))?;
    packed.truncate(size);
    packed.shrink_to_fit();
    Ok(packed)
}

pub(crate) fn unpack(packed: &[u8], limit: usize) -> Result<Vec<u8>> {
    thread_local! {
        static INPUT: RefCell<Decompress> = RefCell::new(Decompress::new(false));
    }
    let mut output = Vec::new();
    INPUT.with_borrow_mut(|stream| {
        // Each frame starts a new stream even if the previous frame failed.
        stream.reset(false);
        inflate(stream, packed, &mut output, limit)
    })?;
    Ok(output)
}

fn consumed(before: u64, after: u64) -> Result<usize> {
    usize::try_from(after - before).map_err(|_| invalid("Terminal data is too large."))
}

fn inflate(
    stream: &mut Decompress,
    mut input: &[u8],
    output: &mut Vec<u8>,
    limit: usize,
) -> Result<()> {
    let corrupt = || invalid("Remote terminal data could not be unpacked.");
    let room = limit.saturating_add(1);
    output.reserve_exact(input.len().saturating_mul(4).saturating_add(256).min(room));
    loop {
        if output.len() == output.capacity() {
            output.reserve_exact(output.len().max(256).min(room - output.len()));
        }
        let (before, produced) = (stream.total_in(), output.len());
        let status = stream
            .decompress_vec(input, output, FlushDecompress::Sync)
            .map_err(|_| corrupt())?;
        if output.len() > limit {
            return Err(invalid("Remote terminal data exceeds its bound."));
        }
        let used = consumed(before, stream.total_in())?;
        input = &input[used..];
        if status == Status::StreamEnd {
            return input.is_empty().ok_or_else(corrupt);
        }
        if input.is_empty() && output.len() < output.capacity() {
            return Err(corrupt());
        }
        if used == 0 && output.len() == produced && output.len() < output.capacity() {
            return Err(corrupt());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    fn packed_at(level: u32, body: &[u8]) -> Vec<u8> {
        let level = flate2::Compression::new(level);
        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), level);
        encoder.write_all(body).unwrap();
        encoder.finish().unwrap()
    }

    proptest::proptest! {
        #[test]
        fn only_one_complete_stream_fits_its_unpacked_budget(
            pattern in proptest::collection::vec(proptest::num::u8::ANY, 1..256),
            repeats in 1..64usize,
            level in 0..=9u32,
            cut in proptest::num::usize::ANY,
        ) {
            let body = pattern.repeat(repeats);
            assert_eq!(unpack(&pack(&body).unwrap(), body.len()).unwrap(), body);
            let mut packed = packed_at(level, &body);
            assert_eq!(unpack(&packed, body.len()).unwrap(), body);
            assert!(unpack(&packed, body.len() - 1).is_err());
            assert!(unpack(&packed[..cut % packed.len()], body.len()).is_err());
            packed.push(0);
            assert!(unpack(&packed, body.len()).is_err());
        }
    }
}
