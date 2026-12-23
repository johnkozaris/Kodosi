//! What libva's headers declare, as far as the encoder uses it.

use std::ffi::{c_char, c_int, c_uint, c_void};

pub type Id = c_uint;
pub type Status = c_int;
pub type Handle = *mut c_void;
pub type Message = unsafe extern "C" fn(*mut c_void, *const c_char);

pub const SUCCESS: Status = 0;
pub const BAD_BITSTREAM: u32 = 0x8000;
pub const ENCODING_ERROR: Status = 0x18;
pub const OUT_OF_RANGE: Status = -1;
pub const NO_ID: Id = Id::MAX;

pub const H264_HIGH: c_int = 7;
pub const HEVC_MAIN: c_int = 17;
pub const NO_PROFILE: c_int = -1;
pub const ENCODE: c_int = 6;
pub const ENCODE_LOW_POWER: c_int = 8;
pub const VIDEO_PROCESSING: c_int = 10;

pub const ATTRIBUTE_FORMAT: c_int = 0;
pub const ATTRIBUTE_RATE_CONTROL: c_int = 5;
pub const ATTRIBUTE_PACKED_HEADERS: c_int = 10;
pub const ATTRIBUTE_ROI: c_int = 25;
pub const ATTRIBUTE_PREDICTION: c_int = 39;
pub const ATTRIBUTE_HEVC_FEATURES: c_int = 50;
pub const ATTRIBUTE_HEVC_BLOCKS: c_int = 51;
pub const NOT_SUPPORTED: u32 = 0x8000_0000;
pub const BOTH_LISTS: u32 = 0x4;
pub const FORMAT_YUV420: u32 = 0x1;
pub const FORMAT_RGB32: u32 = 0x2_0000;
pub const CONSTANT_QUANTIZER: u32 = 0x10;
pub const PACKED_SEQUENCE: u32 = 0x1;
pub const PACKED_SLICE: u32 = 0x4;

pub const FOURCC_NV12: u32 = u32::from_le_bytes(*b"NV12");
pub const FOURCC_BGRX: u32 = u32::from_le_bytes(*b"BGRX");
pub const FOURCC_XRGB: u32 = u32::from_le_bytes(*b"XRGB");
pub const FOURCC_RGBX: u32 = u32::from_le_bytes(*b"RGBX");
pub const DRM_XRGB8888: u32 = u32::from_le_bytes(*b"XR24");
pub const DRM_XBGR8888: u32 = u32::from_le_bytes(*b"XB24");

pub const CODED: c_int = 21;
pub const SEQUENCE: c_int = 22;
pub const PICTURE: c_int = 23;
pub const SLICE: c_int = 24;
pub const PACKED_HEADER: c_int = 25;
pub const PACKED_DATA: c_int = 26;
pub const MISC: c_int = 27;
pub const REGION_QUALITY: c_int = 10;
pub const PIPELINE: c_int = 41;

pub const SHORT_TERM_REFERENCE: u32 = 0x8;
pub const CURRENT_BEFORE: u32 = 0x10;
pub const PICTURE_INVALID: u32 = 0x1;
pub const PROGRESSIVE: c_int = 1;
pub const ATTRIBUTE_PIXEL_FORMAT: c_int = 1;
pub const ATTRIBUTE_ALIGNMENT: c_int = 10;
pub const ATTRIBUTE_MEMORY_TYPE: c_int = 6;
pub const ATTRIBUTE_EXTERNAL_BUFFERS: c_int = 7;
pub const DRM_PRIME_2: i32 = 0x4000_0000;
pub const SETTABLE: u32 = 0x2;
pub const INTEGER: c_int = 1;
pub const POINTER: c_int = 3;

pub const STANDARD_BT709: c_int = 2;
pub const RANGE_LIMITED: u8 = 1;
pub const RANGE_FULL: u8 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ConfigAttribute {
    pub kind: c_int,
    pub value: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union Value {
    pub integer: i32,
    pub pointer: *mut c_void,
}

#[repr(C)]
pub struct SurfaceAttribute {
    pub kind: c_int,
    pub flags: u32,
    pub value_kind: c_int,
    pub value: Value,
}

#[repr(C)]
#[derive(Default)]
pub struct PrimeDescriptor {
    pub fourcc: u32,
    pub width: u32,
    pub height: u32,
    pub object_count: u32,
    pub objects: [PrimeObject; 4],
    pub layer_count: u32,
    pub layers: [PrimeLayer; 4],
}

#[repr(C)]
#[derive(Default)]
pub struct PrimeObject {
    pub fd: c_int,
    pub size: u32,
    pub modifier: u64,
}

#[repr(C)]
#[derive(Default)]
pub struct PrimeLayer {
    pub drm_format: u32,
    pub plane_count: u32,
    pub objects: [u32; 4],
    pub offsets: [u32; 4],
    pub pitches: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ImageFormat {
    pub fourcc: u32,
    pub byte_order: u32,
    pub bits_per_pixel: u32,
    pub depth: u32,
    pub red_mask: u32,
    pub green_mask: u32,
    pub blue_mask: u32,
    pub alpha_mask: u32,
    pub reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Image {
    pub id: Id,
    pub format: ImageFormat,
    pub buffer: Id,
    pub width: u16,
    pub height: u16,
    pub data_size: u32,
    pub planes: u32,
    pub pitches: [u32; 3],
    pub offsets: [u32; 3],
    pub palette_entries: i32,
    pub entry_bytes: i32,
    pub component_order: [i8; 4],
    pub reserved: [u32; 4],
}

#[repr(C)]
#[derive(Default)]
pub struct CodedSegment {
    pub size: u32,
    pub bit_offset: u32,
    pub status: u32,
    pub reserved: u32,
    pub data: *const u8,
    pub next: *const Self,
    pub padding: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PackedHeader {
    pub kind: u32,
    pub bit_length: u32,
    pub has_emulation_bytes: u8,
    pub reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Rectangle {
    pub x: i16,
    pub y: i16,
    pub width: u16,
    pub height: u16,
}

#[repr(C)]
pub struct RegionQuality {
    pub rectangle: Rectangle,
    pub delta: i8,
    pub padding: u8,
}

#[repr(C)]
pub struct Regions {
    pub count: u32,
    pub maximum: i8,
    pub minimum: i8,
    pub padding: [u8; 2],
    pub regions: *const RegionQuality,
    pub flags: u32,
    pub reserved: [u32; 4],
}

// VAEncMiscParameterBuffer.data starts directly after its 32-bit tag,
// even when the contained parameter has a native-width pointer.
#[repr(C, packed(4))]
pub struct RegionBuffer {
    pub kind: c_int,
    pub parameters: Regions,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ColourProperties {
    pub chroma_sample_location: u8,
    pub range: u8,
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
    pub reserved: [u8; 3],
}

#[repr(C)]
pub struct Pipeline {
    pub surface: Id,
    pub surface_region: *const Rectangle,
    pub surface_standard: c_int,
    pub output_region: *const Rectangle,
    pub background: u32,
    pub output_standard: c_int,
    pub flags: u32,
    pub filter_flags: u32,
    pub filters: *mut Id,
    pub filter_count: u32,
    pub forward_references: *mut Id,
    pub forward_reference_count: u32,
    pub backward_references: *mut Id,
    pub backward_reference_count: u32,
    pub rotation: u32,
    pub blend: *const c_void,
    pub mirror: u32,
    pub additional_outputs: *mut Id,
    pub additional_output_count: u32,
    pub input_surface_flag: u32,
    pub output_surface_flag: u32,
    pub input_colours: ColourProperties,
    pub output_colours: ColourProperties,
    pub processing_mode: c_int,
    pub hdr_metadata: *mut c_void,
    pub reserved: [u32; 16],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PictureH264 {
    pub surface: Id,
    pub frame_index: u32,
    pub flags: u32,
    pub top_order: i32,
    pub bottom_order: i32,
    pub reserved: [u32; 4],
}

impl PictureH264 {
    pub const NONE: Self = Self {
        surface: NO_ID,
        frame_index: 0,
        flags: PICTURE_INVALID,
        top_order: 0,
        bottom_order: 0,
        reserved: [0; 4],
    };
}

#[repr(C)]
pub struct SequenceH264 {
    pub sequence_set: u8,
    pub level: u8,
    pub intra_period: u32,
    pub idr_period: u32,
    pub ip_period: u32,
    pub bits_per_second: u32,
    pub reference_frames: u32,
    pub width_in_blocks: u16,
    pub height_in_blocks: u16,
    pub fields: u32,
    pub luma_depth_minus8: u8,
    pub chroma_depth_minus8: u8,
    pub frames_in_order_cycle: u8,
    pub offset_for_non_reference: i32,
    pub offset_for_top_to_bottom: i32,
    pub offsets_for_reference: [i32; 256],
    pub cropping: u8,
    pub crop_left: u32,
    pub crop_right: u32,
    pub crop_top: u32,
    pub crop_bottom: u32,
    pub vui_present: u8,
    pub vui_fields: u32,
    pub aspect_ratio: u8,
    pub sample_width: u32,
    pub sample_height: u32,
    pub units_in_tick: u32,
    pub time_scale: u32,
    pub reserved: [u32; 4],
}

#[repr(C)]
pub struct PictureParametersH264 {
    pub current: PictureH264,
    pub references: [PictureH264; 16],
    pub coded: Id,
    pub picture_set: u8,
    pub sequence_set: u8,
    pub last_picture: u8,
    pub frame_number: u16,
    pub initial_quantizer: u8,
    pub list0_references_minus1: u8,
    pub list1_references_minus1: u8,
    pub chroma_offset: i8,
    pub second_chroma_offset: i8,
    pub fields: u32,
    pub reserved: [u32; 4],
}

#[repr(C)]
pub struct SliceH264 {
    pub first_block: u32,
    pub blocks: u32,
    pub block_info: Id,
    pub slice_type: u8,
    pub picture_set: u8,
    pub idr_id: u16,
    pub order_lsb: u16,
    pub delta_order_bottom: i32,
    pub delta_order: [i32; 2],
    pub direct_spatial: u8,
    pub override_references: u8,
    pub list0_references_minus1: u8,
    pub list1_references_minus1: u8,
    pub list0: [PictureH264; 32],
    pub list1: [PictureH264; 32],
    pub weights: [u8; 778],
    pub cabac_init: u8,
    pub quantizer_delta: i8,
    pub deblocking_off: u8,
    pub alpha_offset: i8,
    pub beta_offset: i8,
    pub reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PictureHevc {
    pub surface: Id,
    pub order: i32,
    pub flags: u32,
    pub reserved: [u32; 4],
}

impl PictureHevc {
    pub const NONE: Self = Self {
        surface: NO_ID,
        order: 0,
        flags: PICTURE_INVALID,
        reserved: [0; 4],
    };
}

#[repr(C)]
pub struct SequenceHevc {
    pub profile: u8,
    pub level: u8,
    pub tier: u8,
    pub intra_period: u32,
    pub idr_period: u32,
    pub ip_period: u32,
    pub bits_per_second: u32,
    pub width: u16,
    pub height: u16,
    pub fields: u32,
    pub log2_min_block_minus3: u8,
    pub log2_block_range: u8,
    pub log2_min_transform_minus2: u8,
    pub log2_transform_range: u8,
    pub depth_inter: u8,
    pub depth_intra: u8,
    pub pcm_luma_depth_minus1: u32,
    pub pcm_chroma_depth_minus1: u32,
    pub log2_min_pcm_minus3: u32,
    pub log2_max_pcm_minus3: u32,
    pub vui_present: u8,
    pub vui_fields: u32,
    pub aspect_ratio: u8,
    pub sample_width: u32,
    pub sample_height: u32,
    pub units_in_tick: u32,
    pub time_scale: u32,
    pub min_spatial_segmentation: u16,
    pub max_bytes_per_picture_denominator: u8,
    pub max_bits_per_block_denominator: u8,
    pub screen_content_fields: u32,
    pub reserved: [u32; 7],
}

#[repr(C)]
pub struct PictureParametersHevc {
    pub current: PictureHevc,
    pub references: [PictureHevc; 15],
    pub coded: Id,
    pub collocated_reference: u8,
    pub last_picture: u8,
    pub initial_quantizer: u8,
    pub quantizer_delta_depth: u8,
    pub cb_offset: i8,
    pub cr_offset: i8,
    pub tile_columns_minus1: u8,
    pub tile_rows_minus1: u8,
    pub column_widths_minus1: [u8; 19],
    pub row_heights_minus1: [u8; 21],
    pub log2_parallel_merge_minus2: u8,
    pub most_tree_bits: u8,
    pub list0_default_minus1: u8,
    pub list1_default_minus1: u8,
    pub picture_set: u8,
    pub nal_unit_type: u8,
    pub fields: u32,
    pub hierarchical_level_plus1: u8,
    pub byte_reserved: u8,
    pub screen_content_fields: u16,
    pub reserved: [u32; 15],
}

#[repr(C)]
pub struct SliceHevc {
    pub address: u32,
    pub trees: u32,
    pub slice_type: u8,
    pub picture_set: u8,
    pub list0_references_minus1: u8,
    pub list1_references_minus1: u8,
    pub list0: [PictureHevc; 15],
    pub list1: [PictureHevc; 15],
    pub weights: [u8; 182],
    pub merge_candidates: u8,
    pub quantizer_delta: i8,
    pub cb_offset: i8,
    pub cr_offset: i8,
    pub beta_offset: i8,
    pub tc_offset: i8,
    pub fields: u32,
    pub weight_table_offset: u32,
    pub weight_table_length: u32,
    pub reserved: [u32; 6],
}

const _: () = {
    assert!(size_of::<ConfigAttribute>() == 8);
    assert!(size_of::<SurfaceAttribute>() == 24);
    assert!(size_of::<PrimeDescriptor>() == 312);
    assert!(size_of::<Image>() == 120);
    assert!(size_of::<CodedSegment>() == 48);
    assert!(size_of::<PackedHeader>() == 28);
    assert!(size_of::<RegionQuality>() == 10);
    assert!(size_of::<Regions>() == 40);
    assert!(size_of::<RegionBuffer>() == 44);
    assert!(std::mem::offset_of!(RegionBuffer, parameters) == 4);
    assert!(std::mem::offset_of!(Regions, regions) == 8);
    assert!(size_of::<Pipeline>() == 224);
    assert!(size_of::<PictureH264>() == 36);
    assert!(size_of::<SequenceH264>() == 1132);
    assert!(size_of::<PictureParametersH264>() == 648);
    assert!(size_of::<SliceH264>() == 3140);
    assert!(size_of::<PictureHevc>() == 28);
    assert!(size_of::<SequenceHevc>() == 116);
    assert!(size_of::<PictureParametersHevc>() == 576);
    assert!(size_of::<SliceHevc>() == 1076);
};

macro_rules! zeroed_by_default {
    ($($structure:ty),*) => {
        $(impl Default for $structure {
            fn default() -> Self {
                // SAFETY: the structure is plain C data: numbers, and pointers that may be null.
                unsafe { std::mem::zeroed() }
            }
        })*
    };
}

zeroed_by_default!(
    Pipeline,
    SequenceH264,
    PictureParametersH264,
    SliceH264,
    SequenceHevc,
    PictureParametersHevc,
    SliceHevc
);
