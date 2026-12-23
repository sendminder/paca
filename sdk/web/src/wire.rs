//! Serde adapters for scalars whose JSON and protobuf representations differ.
use serde::{Deserialize, Deserializer, Serializer, de::Error};

pub mod decimal {
    use super::*;

    pub fn serialize<S: Serializer>(value: &i64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(value)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
        let text = String::deserialize(deserializer)?;
        let value = text
            .parse::<i64>()
            .map_err(|_| D::Error::custom("invalid i64"))?;
        if value.to_string() != text {
            return Err(D::Error::custom("expected a canonical decimal string"));
        }
        Ok(value)
    }
}

pub mod bytes {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};

    pub fn serialize<S: Serializer>(value: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(value))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        STANDARD
            .decode(text)
            .map_err(|_| D::Error::custom("invalid base64"))
    }
}

#[cfg(test)]
mod tests {
    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Item {
        #[serde(with = "super::decimal")]
        id: i64,
        #[serde(with = "super::bytes")]
        data: Vec<u8>,
    }

    #[test]
    fn lossless_wire_scalars() {
        let item = Item {
            id: i64::MAX,
            data: vec![0, 255, 1],
        };
        let encoded = serde_json::to_string(&item).unwrap();
        assert_eq!(encoded, r#"{"id":"9223372036854775807","data":"AP8B"}"#);
        assert_eq!(serde_json::from_str::<Item>(&encoded).unwrap(), item);
        for invalid in [
            r#"{"id":7,"data":"AP8B"}"#,
            r#"{"id":"007","data":"AP8B"}"#,
            r#"{"id":"7","data":"..."}"#,
        ] {
            assert!(serde_json::from_str::<Item>(invalid).is_err());
        }
    }
}
