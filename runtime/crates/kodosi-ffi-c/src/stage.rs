use super::{
    here,
    instance::{answered, payload},
};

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
            here::step_stage(
                payload(stage, stage_length)?,
                payload(action, action_length)?,
            )
        })
    }
}
