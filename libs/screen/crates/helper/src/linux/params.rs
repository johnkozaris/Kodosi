//! What the helper asks of a PipeWire stream.

use pipewire::spa::{
    self,
    param::{
        ParamType,
        format::{FormatProperties, MediaSubtype, MediaType},
        video::{VideoFormat, VideoInfoRaw},
    },
    pod::{ChoiceValue, Object, Pod, Property, PropertyFlags, Value, serialize::PodSerializer},
    sys as spa_sys,
    utils::{Choice, ChoiceEnum, ChoiceFlags, Fraction, Id, Rectangle, SpaTypes},
};

use super::frames::LARGEST_POINTER;

const FRAME_RATE: u32 = 60;
const DAMAGE_RECTANGLES: i32 = 16;
pub(super) const LINEAR: u64 = 0;

pub(super) fn format(modifier: Option<u64>) -> Option<Vec<u8>> {
    let mut object = spa::pod::object!(
        SpaTypes::ObjectParamFormat,
        ParamType::EnumFormat,
        spa::pod::property!(FormatProperties::MediaType, Id, MediaType::Video),
        spa::pod::property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        spa::pod::property!(
            FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            VideoFormat::BGRx,
            VideoFormat::BGRx,
            VideoFormat::BGRA,
            VideoFormat::RGBx,
            VideoFormat::RGBA,
        ),
        spa::pod::property!(
            FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            Rectangle {
                width: 1920,
                height: 1080
            },
            Rectangle {
                width: 1,
                height: 1
            },
            Rectangle {
                width: 16384,
                height: 16384
            }
        ),
        spa::pod::property!(
            FormatProperties::VideoFramerate,
            Fraction,
            Fraction { num: 0, denom: 1 }
        ),
        spa::pod::property!(
            FormatProperties::VideoMaxFramerate,
            Choice,
            Range,
            Fraction,
            Fraction {
                num: FRAME_RATE,
                denom: 1
            },
            Fraction { num: 1, denom: 1 },
            Fraction {
                num: FRAME_RATE,
                denom: 1
            }
        ),
    );
    if let Some(modifier) = modifier.and_then(|modifier| i64::try_from(modifier).ok()) {
        object.properties.push(Property {
            key: FormatProperties::VideoModifier.as_raw(),
            flags: PropertyFlags::MANDATORY | PropertyFlags::DONT_FIXATE,
            value: Value::Choice(ChoiceValue::Long(Choice(
                ChoiceFlags::empty(),
                ChoiceEnum::Enum {
                    default: modifier,
                    alternatives: vec![modifier],
                },
            ))),
        });
    }
    serialize(object)
}

pub(super) fn modifier(format: &Pod, info: &VideoInfoRaw) -> Option<u64> {
    format
        .as_object()
        .ok()?
        .find_prop(Id(spa_sys::SPA_FORMAT_VIDEO_modifier))?;
    Some(info.modifier())
}

pub(super) fn metas() -> Vec<Vec<u8>> {
    let cursor = |side: i32| {
        i32::try_from(size_of::<spa_sys::spa_meta_cursor>() + size_of::<spa_sys::spa_meta_bitmap>())
            .unwrap_or_default()
            + side * side * 4
    };
    let region = i32::try_from(size_of::<spa_sys::spa_meta_region>()).unwrap_or_default();
    let header = i32::try_from(size_of::<spa_sys::spa_meta_header>()).unwrap_or_default();
    [
        (spa_sys::SPA_META_Header, Value::Int(header)),
        (
            spa_sys::SPA_META_VideoDamage,
            range(
                region * DAMAGE_RECTANGLES,
                region,
                region * DAMAGE_RECTANGLES,
            ),
        ),
        (
            spa_sys::SPA_META_Cursor,
            range(cursor(64), cursor(1), cursor(i32::from(LARGEST_POINTER))),
        ),
    ]
    .into_iter()
    .filter_map(|(kind, size)| {
        serialize(Object {
            type_: spa_sys::SPA_TYPE_OBJECT_ParamMeta,
            id: spa_sys::SPA_PARAM_Meta,
            properties: vec![
                Property {
                    key: spa_sys::SPA_PARAM_META_type,
                    flags: PropertyFlags::empty(),
                    value: Value::Id(Id(kind)),
                },
                Property {
                    key: spa_sys::SPA_PARAM_META_size,
                    flags: PropertyFlags::empty(),
                    value: size,
                },
            ],
        })
    })
    .collect()
}

const fn range(default: i32, min: i32, max: i32) -> Value {
    Value::Choice(ChoiceValue::Int(Choice(
        ChoiceFlags::empty(),
        ChoiceEnum::Range { default, min, max },
    )))
}

fn serialize(object: Object) -> Option<Vec<u8>> {
    PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &Value::Object(object))
        .ok()
        .map(|(bytes, _)| bytes.into_inner())
}
