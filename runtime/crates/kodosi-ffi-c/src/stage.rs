use crate::instance::{answered, payload};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_stage_step(
    stage: *const u8,
    stage_length: usize,
    action: *const u8,
    action_length: usize,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    unsafe {
        answered(out, capacity, || {
            step(
                payload(stage, stage_length)?,
                payload(action, action_length)?,
            )
        })
    }
}

#[cfg(feature = "host")]
fn step(stage: &[u8], action: &[u8]) -> Result<Vec<u8>, i32> {
    use kodosi_runtime::stage::{Stage, step};
    let stage = if stage.is_empty() {
        Ok(Stage::default())
    } else {
        serde_json::from_slice(stage)
    };
    let (Ok(stage), Ok(action)) = (stage, serde_json::from_slice(action)) else {
        return Err(crate::KODOSI_FFI_DESER_FAILED);
    };
    serde_json::to_vec(&step(stage, action)).map_err(|_| crate::KODOSI_FFI_DESER_FAILED)
}

#[cfg(not(feature = "host"))]
fn step(_stage: &[u8], _action: &[u8]) -> Result<Vec<u8>, i32> {
    Err(crate::KODOSI_FFI_PLATFORM_FAILED)
}
