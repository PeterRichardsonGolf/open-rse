pub(super) const IKE_HEADER: &[u8] = b"\x04\0\0\0ike\0\x22\x7d\x31\x01";

#[derive(Clone, Copy)]
pub(super) struct Reader<'a> {
    pub(super) rest: &'a [u8],
    pub(super) offset: usize,
}

impl<'a> Reader<'a> {
    pub(super) fn new(rest: &'a [u8]) -> Self {
        Self { rest, offset: 0 }
    }

    pub(super) fn take(&mut self, len: usize) -> Result<&'a [u8], String> {
        let (value, rest) = self
            .rest
            .split_at_checked(len)
            .ok_or_else(|| format!("Need {len} bytes at offset {}", self.offset))?;
        self.rest = rest;
        self.offset += len;
        Ok(value)
    }

    pub(super) fn array<const N: usize>(&mut self) -> Result<[u8; N], String> {
        Ok(self.take(N)?.try_into().unwrap())
    }

    pub(super) fn u8(&mut self) -> Result<u8, String> {
        Ok(self.array::<1>()?[0])
    }

    pub(super) fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    pub(super) fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    pub(super) fn f32_quad(&mut self) -> Result<[f32; 4], String> {
        Ok(self.words()?.map(f32::from_bits))
    }

    pub(super) fn words<const N: usize>(&mut self) -> Result<[u32; N], String> {
        let mut words = [0; N];
        for word in &mut words {
            *word = self.u32()?;
        }
        Ok(words)
    }

    pub(super) fn count(&mut self) -> Result<usize, String> {
        Ok(self.u32()? as usize)
    }

    pub(super) fn counted_bytes(&mut self) -> Result<&'a [u8], String> {
        let len = self.count()?;
        self.take(len)
    }

    pub(super) fn counted_str(&mut self) -> Result<&'a str, String> {
        let offset = self.offset;
        std::str::from_utf8(self.counted_bytes()?)
            .map_err(|_| format!("Invalid text at offset {offset}"))
    }

    pub(super) fn list<T>(
        &mut self,
        min_size: usize,
        mut read: impl FnMut(&mut Self) -> Result<T, String>,
    ) -> Result<Vec<T>, String> {
        let count = self.count()?;
        if count > self.rest.len() / min_size {
            return Err(format!("Invalid count {count} at offset {}", self.offset));
        }
        (0..count).map(|_| read(self)).collect()
    }

    pub(super) fn ike_header(&mut self) -> Result<Option<&'a [u8]>, String> {
        if self.rest.starts_with(IKE_HEADER) {
            Ok(Some(self.take(IKE_HEADER.len())?))
        } else {
            Ok(None)
        }
    }

    pub(super) fn finish(&self) -> Result<(), String> {
        if self.rest.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "{} trailing bytes at offset {}",
                self.rest.len(),
                self.offset
            ))
        }
    }
}
