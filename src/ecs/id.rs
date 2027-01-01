//! Identities: 64 random bits, never zero, that a rename does not change.

use std::{
    collections::hash_map::RandomState,
    fmt,
    hash::BuildHasher,
    num::NonZeroU64,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

/// Bits for a new identity: the clock and a counter, hashed with the random keys
/// that the standard library draws from the system for each hasher.
fn random_bits() -> NonZeroU64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    loop {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        if let Some(bits) = NonZeroU64::new(RandomState::new().hash_one((nanos, count))) {
            return bits;
        }
    }
}

/// Told apart from every other entity of the scene by 64 bits that were drawn
/// when it was created, so that two scenes rarely give the same one twice.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct EntityId(u64);

impl EntityId {
    /// A new identity.
    pub fn random() -> Self {
        Self(random_bits().get())
    }

    /// The identity with these bits; `None` for zero, which means no entity.
    pub fn from_bits(bits: u64) -> Option<Self> {
        (bits != 0).then_some(Self(bits))
    }

    pub fn bits(self) -> u64 {
        self.0
    }
}

/// Sixteen hexadecimal digits in four groups, like `9F3A·61C2·D07B·4E18`.
impl fmt::Display for EntityId {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d] = [48, 32, 16, 0].map(|shift| (self.0 >> shift) as u16);
        write!(out, "{a:04X}·{b:04X}·{c:04X}·{d:04X}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identity_shows_as_four_groups() {
        let id = EntityId::from_bits(0x9F3A_61C2_D07B_4E18).unwrap();
        assert_eq!(id.to_string(), "9F3A·61C2·D07B·4E18");
        assert!(EntityId::from_bits(0).is_none());
    }
}

/// Tells a model of the library apart from every other. The scenes keep it, so the
/// file of a model can be renamed or imported again.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct ModelId(NonZeroU64);

impl ModelId {
    /// A new identity.
    pub fn random() -> Self {
        Self(random_bits())
    }

    /// The identity with these bits; `None` for zero, which means no model.
    pub fn from_bits(bits: u64) -> Option<Self> {
        NonZeroU64::new(bits).map(Self)
    }

    pub fn bits(self) -> u64 {
        self.0.get()
    }
}

/// Tells a particle effect of the library apart from every other. The scenes keep it, so
/// the file of an effect can be renamed.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct EffectId(NonZeroU64);

impl EffectId {
    /// A new identity.
    pub fn random() -> Self {
        Self(random_bits())
    }

    /// The identity with these bits; `None` for zero, which means no effect.
    pub fn from_bits(bits: u64) -> Option<Self> {
        NonZeroU64::new(bits).map(Self)
    }

    pub fn bits(self) -> u64 {
        self.0.get()
    }
}

/// Tells a material of the library apart from every other. The models keep it, so the
/// file of a material can be renamed.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct MaterialId(NonZeroU64);

impl MaterialId {
    /// A new identity.
    pub fn random() -> Self {
        Self(random_bits())
    }

    /// The identity with these bits; `None` for zero, which means no material.
    pub fn from_bits(bits: u64) -> Option<Self> {
        NonZeroU64::new(bits).map(Self)
    }

    pub fn bits(self) -> u64 {
        self.0.get()
    }
}

/// Tells a texture of the library apart from every other. The materials keep it, so the
/// file of a texture can be renamed.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct TextureId(NonZeroU64);

impl TextureId {
    /// A new identity.
    pub fn random() -> Self {
        Self(random_bits())
    }

    /// The identity with these bits; `None` for zero, which means no texture.
    pub fn from_bits(bits: u64) -> Option<Self> {
        NonZeroU64::new(bits).map(Self)
    }

    pub fn bits(self) -> u64 {
        self.0.get()
    }
}
