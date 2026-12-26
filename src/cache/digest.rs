use std::fmt::{self, Display, Formatter};

use blake3::{Hash, Hasher};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Digest(Hash);

impl Digest {
    pub fn of(bytes: &[u8]) -> Self {
        Self(blake3::hash(bytes))
    }

    pub fn bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl Display for Digest {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        out.write_str(&self.0.to_hex())
    }
}

#[derive(Default)]
pub struct FieldHasher(Hasher);

impl FieldHasher {
    pub fn add(&mut self, field: impl AsRef<[u8]>) -> &mut Self {
        let bytes = field.as_ref();
        self.0.update(&(bytes.len() as u64).to_le_bytes());
        self.0.update(bytes);
        self
    }

    pub fn add_digest(&mut self, digest: Digest) -> &mut Self {
        self.add(digest.bytes())
    }

    pub fn finish(&self) -> Digest {
        Digest(self.0.finalize())
    }
}
