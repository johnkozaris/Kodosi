//! The C interface of libghostty-vt, as bindgen reads it. `ghostty-vt` makes it safe to use.
#![allow(
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals,
    clippy::missing_safety_doc
)]

// Windows compilers store an enum as `int`, all others as `unsigned int`.
#[cfg(windows)]
type Enum = std::os::raw::c_int;
#[cfg(not(windows))]
type Enum = std::os::raw::c_uint;

include!("bindings.rs");
