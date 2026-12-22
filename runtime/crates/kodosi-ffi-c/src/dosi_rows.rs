use crate::KODOSI_FFI_DESER_FAILED;
use crate::instance::{answered, payload};
use kodosi_runtime::dosi::rows::{Item, plan};

/// Arrange Dosi item metadata into rows of source indices. No message bodies are needed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_dosi_rows(
    items: *const u8,
    length: usize,
    busy: bool,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    unsafe {
        answered(out, capacity, || {
            let items: Vec<Item> = serde_json::from_slice(payload(items, length)?)
                .map_err(|_| KODOSI_FFI_DESER_FAILED)?;
            serde_json::to_vec(&plan(&items, busy)).map_err(|_| KODOSI_FFI_DESER_FAILED)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn replies_and_questions_keep_their_source_items_when_work_folds()
    -> Result<(), serde_json::Error> {
        let metadata = serde_json::to_vec(&json!([
            {"kind":"person","turn":"t"},
            {"kind":"text","turn":"t","computer":"a"},
            {"kind":"tool","turn":"t","computer":"b","file":["canvas","file"]},
            {"kind":"question","turn":"t","computer":"b","answered":true},
            {"kind":"tool","turn":"t","computer":"b","file":["canvas","file"]},
            {"kind":"question","turn":"t","computer":"b"},
            {"kind":"text","turn":"t","computer":"b"},
            {"kind":"text","turn":"t","computer":"b","empty":true}
        ]))?;
        let read = |busy| {
            let call = |out: &mut [u8]| unsafe {
                kodosi_dosi_rows(
                    metadata.as_ptr(),
                    metadata.len(),
                    busy,
                    out.as_mut_ptr(),
                    out.len(),
                )
            };
            let mut short = [42; 4];
            let length = call(&mut short);
            assert!(length > 4);
            assert_eq!(short, [42; 4]);
            let mut bytes = vec![0; usize::try_from(length).unwrap_or_default()];
            assert_eq!(call(&mut bytes), length);
            serde_json::from_slice::<Value>(&bytes)
        };
        let open = read(true)?;
        assert_eq!(open[1], json!({"kind":"item","items":[1],"start":1}));
        assert_eq!(open[2], json!({"kind":"file","items":[2,4],"start":2}));
        assert_eq!(open[4], json!({"kind":"item","items":[5]}));
        assert_eq!(
            read(false)?,
            json!([
                {"kind":"item","items":[0],"start":0},
                {"kind":"item","items":[1],"start":1},
                {"kind":"work","items":[3],"start":2,"work":{"edits":[],"marks":[],"touched":[],"failed":0,"running":false,"seconds":0}},
                {"kind":"item","items":[6]},
                {"kind":"file","items":[2,4]},
                {"kind":"footer","items":[6]},
                {"kind":"item","items":[5]}
            ])
        );
        Ok(())
    }
}
