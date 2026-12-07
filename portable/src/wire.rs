use serde::{
    Deserialize, Deserializer,
    de::{self, MapAccess, Visitor, value::MapAccessDeserializer},
};
use std::{collections::BTreeMap, fmt, marker::PhantomData};
// Structs normally deserialize from positional arrays as well. A provider
// message on the wire must name its fields, including inside the envelope.
pub(crate) struct Object<T>(pub(crate) T);
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Fields<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Fields<T> {
            type Value = Object<T>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Object<T>, M::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        d.deserialize_map(Fields(PhantomData))
    }
}

pub fn optional_object<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    Option::<Object<T>>::deserialize(d).map(|object| object.map(|value| value.0))
}

pub fn headers<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, String>, D::Error> {
    struct Headers;
    impl<'de> Visitor<'de> for Headers {
        type Value = BTreeMap<String, String>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a map of unique HTTP headers")
        }
        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut headers = BTreeMap::new();
            while let Some((name, value)) = map.next_entry::<String, String>()? {
                if headers.insert(name.to_ascii_lowercase(), value).is_some() {
                    return Err(de::Error::custom("duplicate fixture header"));
                }
            }
            Ok(headers)
        }
    }
    d.deserialize_map(Headers)
}

// Empty struct variants reject unexpected fields on the wire and let the
// public Rust API keep the more natural unit variants.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum WireFault {
    ConnectionDrop {},
    AcceptThenDrop {},
    TruncatedResponse { after_bytes: usize },
}

impl From<WireFault> for crate::Fault {
    fn from(value: WireFault) -> Self {
        match value {
            WireFault::ConnectionDrop {} => Self::ConnectionDrop,
            WireFault::AcceptThenDrop {} => Self::AcceptThenDrop,
            WireFault::TruncatedResponse { after_bytes } => Self::TruncatedResponse { after_bytes },
        }
    }
}
