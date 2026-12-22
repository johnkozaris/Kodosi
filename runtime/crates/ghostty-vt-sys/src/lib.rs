#![allow(unsafe_code)]

#[allow(
    clippy::doc_markdown,
    clippy::missing_safety_doc,
    clippy::struct_field_names,
    clippy::too_many_arguments,
    clippy::undocumented_unsafe_blocks,
    clippy::unreadable_literal,
    dead_code,
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals,
    rustdoc::bare_urls,
    rustdoc::broken_intra_doc_links,
    rustdoc::invalid_html_tags
)]
mod bindings {
    // Windows compilers store an enum as `int`, all others as `unsigned int`.
    #[cfg(windows)]
    type Enum = ::std::os::raw::c_int;
    #[cfg(not(windows))]
    type Enum = ::std::os::raw::c_uint;

    include!("bindings.rs");
}

#[allow(clippy::wildcard_imports)]
pub(crate) use bindings::*;

pub mod raw;
