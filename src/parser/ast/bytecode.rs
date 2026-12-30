use crate::parser::prelude::*;

pub struct ByteCodeRef {
    size: u32,
    inner: Vec<u8>,
}

impl std::fmt::Debug for ByteCodeRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use crate::parser::ast::ParsedFunctionBytecode;

        let parsed = ParsedFunctionBytecode::parse(&self.inner)
            .ok()
            .map(|(_, parsed)| parsed);
        let mut debug = f.debug_struct("ByteCodeRef");
        debug.field("size", &self.size);

        if let Some(parsed) = &parsed {
            debug.field("instructions", &parsed.instructions);
        } else {
            debug.field("inner", &self.inner);
        }

        debug.finish()
    }
}

impl WithParsing for ByteCodeRef {
    fn parse(i: &[u8]) -> nom::IResult<&[u8], Self> {
        let (i, size) = parse_compressed_u32(i)?;
        let (i, inner) = take(size)(i)?;

        Ok((
            i,
            Self {
                size,
                // currently copy the slice, perhaps in the future hold a ref
                inner: inner.to_vec(),
            },
        ))
    }
}

impl ByteCodeRef {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self {
            size: bytes.len() as u32,
            inner: bytes,
        }
    }
}

impl WithWriting for ByteCodeRef {
    fn write(&self, w: &mut BlobWriter) {
        w.write_compressed_u32(self.inner.len() as u32);
        w.write_bytes(&self.inner);
    }
}

impl AsRef<[u8]> for ByteCodeRef {
    fn as_ref(&self) -> &[u8] {
        &self.inner
    }
}
