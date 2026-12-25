#[test]
fn the_apps_compile_against_the_header_of_this_build() {
    let written = include_str!(concat!(env!("OUT_DIR"), "/kodosi_runtime.h"));
    let committed = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../clients/apple/Sources/KodosiKit/kodosi_runtime.h"
    ));
    assert!(
        written == committed,
        "After a change of the C API, copy the header that this build writes to clients/apple/Sources/KodosiKit/kodosi_runtime.h."
    );
}
