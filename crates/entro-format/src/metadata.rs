use crate::{Error, META_MAX};
use serde::{
    de::{self, MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer, Serialize,
};
use std::{collections::HashSet, fmt};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Metadata {
    pub profile: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator: Option<String>,
}

fn validate(meta: &Metadata) -> Result<(), Error> {
    if meta.profile != "static-v1" || meta.name.is_empty() || meta.name.len() > 256 {
        return Err(Error::InvalidMetadata(
            "invalid profile or name length".into(),
        ));
    }
    Ok(())
}

pub fn encode_metadata(meta: &Metadata) -> Result<Vec<u8>, Error> {
    validate(meta)?;
    if meta
        .generator
        .as_ref()
        .is_some_and(|value| value.len() > META_MAX)
    {
        return Err(Error::LimitExceeded("META bytes"));
    }
    let bytes = serde_json::to_vec(meta).map_err(json_error)?;
    if bytes.len() > META_MAX {
        return Err(Error::LimitExceeded("META bytes"));
    }
    Ok(bytes)
}

pub fn decode_metadata(bytes: &[u8]) -> Result<Metadata, Error> {
    if bytes.len() > META_MAX {
        return Err(Error::LimitExceeded("META bytes"));
    }
    let input = std::str::from_utf8(bytes).map_err(|e| Error::InvalidMetadata(e.to_string()))?;
    let mut deserializer = serde_json::Deserializer::from_str(input);
    let object = deserializer
        .deserialize_map(MetaVisitor)
        .map_err(json_error)?;
    deserializer.end().map_err(json_error)?;
    validate(&object)?;
    Ok(object)
}

fn json_error(error: serde_json::Error) -> Error {
    Error::InvalidMetadata(error.to_string())
}

struct MetaVisitor;

impl<'de> Visitor<'de> for MetaVisitor {
    type Value = Metadata;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a META JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Metadata, A::Error> {
        let mut keys = HashSet::new();
        let (mut profile, mut name, mut generator) = (None, None, None);
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "profile" => profile = Some(map.next_value::<String>()?),
                "name" => name = Some(map.next_value::<String>()?),
                "generator" => generator = Some(map.next_value::<String>()?),
                _ => {
                    map.next_value::<UniqueJson>()?;
                }
            }
            if !keys.insert(key) {
                return Err(de::Error::custom("duplicate JSON key"));
            }
        }
        Ok(Metadata {
            profile: profile.ok_or_else(|| de::Error::missing_field("profile"))?,
            name: name.ok_or_else(|| de::Error::missing_field("name"))?,
            generator,
        })
    }
}

// Walk ignored values as well so duplicate keys are rejected throughout META.
struct UniqueJson;

impl<'de> Deserialize<'de> for UniqueJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(Self)
    }
}

impl<'de> Visitor<'de> for UniqueJson {
    type Value = Self;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value with unique object keys")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self, A::Error> {
        let mut keys = HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !keys.insert(key) {
                return Err(de::Error::custom("duplicate JSON key"));
            }
            map.next_value::<Self>()?;
        }
        Ok(self)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self, A::Error> {
        while seq.next_element::<Self>()?.is_some() {}
        Ok(self)
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self, E> {
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_json() {
        let valid = br#"{"name":"ok","profile":"static-v1","ext":[{"x":1e400}]}"#;
        let parsed = decode_metadata(valid).unwrap();
        assert_eq!(
            encode_metadata(&parsed).unwrap(),
            br#"{"profile":"static-v1","name":"ok"}"#
        );
        for invalid in [
            &b"\xef\xbb\xbf{}"[..],
            &b"{\"profile\":\"static-v1\",\"name\":\"\xff\"}"[..],
            &br#"{"name":"a","name":"b","profile":"static-v1"}"#[..],
            &br#"{"name":"a","profile":"static-v1","ext":{"x":1,"\u0078":2}}"#[..],
            &br#"{"name":"a","profile":"static-v1","generator":null}"#[..],
            &br#"{"name":1,"profile":"static-v1"}"#[..],
            &br#"{"name":"","profile":"static-v1"}"#[..],
            &br#"{"name":"a","profile":"other"}"#[..],
        ] {
            assert!(matches!(
                decode_metadata(invalid),
                Err(Error::InvalidMetadata(_))
            ));
        }
        let oversized_name = format!(r#"{{"name":"{}","profile":"static-v1"}}"#, "é".repeat(129));
        assert!(decode_metadata(oversized_name.as_bytes()).is_err());
    }
}
