//! Bounded transport helpers for the native FDN expression AST JSON text.

use std::borrow::Cow;
use std::io::{self, Write};

use fourfaam_dice_engine::fdn::Expression;
use serde::de::{self, Visitor};

/// Maximum UTF-8 bytes accepted or emitted for one native AST JSON document.
pub(super) const MAX_AST_JSON_BYTES: usize = 32 * 1024;

/// A borrowed-or-owned AST JSON string, or a marker for a value exceeding the
/// byte cap. The visitor measures decoded UTF-8 bytes before copying escaped
/// JSON strings into an allocation.
#[derive(Debug)]
pub(super) enum AstJsonText<'a> {
    Text(Cow<'a, str>),
    TooLarge,
}

impl<'de: 'a, 'a> serde::Deserialize<'de> for AstJsonText<'a> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct AstJsonTextVisitor<'a>(std::marker::PhantomData<&'a ()>);

        impl<'de: 'a, 'a> Visitor<'de> for AstJsonTextVisitor<'a> {
            type Value = AstJsonText<'a>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("native FDN AST JSON text no longer than 32768 UTF-8 bytes")
            }

            fn visit_borrowed_str<E>(self, value: &'de str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                if value.len() > MAX_AST_JSON_BYTES {
                    Ok(AstJsonText::TooLarge)
                } else {
                    Ok(AstJsonText::Text(Cow::Borrowed(value)))
                }
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                if value.len() > MAX_AST_JSON_BYTES {
                    return Ok(AstJsonText::TooLarge);
                }
                let mut owned = String::new();
                owned
                    .try_reserve_exact(value.len())
                    .map_err(|_| E::custom("AST JSON text allocation failed"))?;
                owned.push_str(value);
                Ok(AstJsonText::Text(Cow::Owned(owned)))
            }

            fn visit_string<E>(self, value: String) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                if value.len() > MAX_AST_JSON_BYTES {
                    Ok(AstJsonText::TooLarge)
                } else {
                    Ok(AstJsonText::Text(Cow::Owned(value)))
                }
            }
        }

        deserializer.deserialize_str(AstJsonTextVisitor(std::marker::PhantomData))
    }
}

/// Failure while serializing a native expression within the AST text cap.
#[derive(Debug, Eq, PartialEq)]
pub(super) enum AstSerializationError {
    TooLarge,
    AllocationFailed,
    InvalidEncoding,
}

/// Serialize the native Phase 7 AST schema without allowing the intermediate
/// AST text buffer to grow beyond the ABI's 32 KiB limit.
pub(super) fn serialize_expression_ast(
    expression: &Expression,
) -> Result<String, AstSerializationError> {
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(MAX_AST_JSON_BYTES)
        .map_err(|_| AstSerializationError::AllocationFailed)?;
    buffer.resize(MAX_AST_JSON_BYTES, 0);
    let mut writer = AstTextWriter {
        buffer,
        len: 0,
        exceeded: false,
    };
    if serde_json::to_writer(&mut writer, expression).is_err() {
        return if writer.exceeded {
            Err(AstSerializationError::TooLarge)
        } else {
            Err(AstSerializationError::AllocationFailed)
        };
    }
    writer.buffer.truncate(writer.len);
    String::from_utf8(writer.buffer).map_err(|_| AstSerializationError::InvalidEncoding)
}

struct AstTextWriter {
    buffer: Vec<u8>,
    len: usize,
    exceeded: bool,
}

impl Write for AstTextWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let remaining = self.buffer.len().saturating_sub(self.len);
        if bytes.len() > remaining {
            self.exceeded = true;
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "native FDN AST JSON text exceeds 32768 UTF-8 bytes",
            ));
        }
        self.buffer[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
