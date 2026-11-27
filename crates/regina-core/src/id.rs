//! Kimlik tipleri.
//!
//! Her varlık türü için ayrı bir tip kullanılır; böylece bir `ClipId` yanlışlıkla
//! `TrackId` yerine verilemez.

use serde::{Deserialize, Serialize};
use std::fmt;

macro_rules! define_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub uuid::Uuid);

        impl $name {
            /// Yeni, rastgele bir kimlik üretir.
            pub fn new() -> Self {
                Self(uuid::Uuid::new_v4())
            }

            /// Kararlı karma değeri (önbellek anahtarı vb. için).
            pub fn as_u64(&self) -> u64 {
                let (hi, lo) = self.0.as_u64_pair();
                hi ^ lo
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                let s = self.0.simple().to_string();
                write!(f, "{}({})", stringify!($name), &s[..8])
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

define_id!(
    /// İçe aktarılmış bir medya varlığı.
    AssetId
);
define_id!(
    /// Zaman çizelgesindeki bir klip.
    ClipId
);
define_id!(
    /// Bir track.
    TrackId
);
define_id!(
    /// Bir sekans.
    SequenceId
);
define_id!(
    /// Birlikte hareket eden klip grubu (ör. aynı dosyanın video ve sesi).
    LinkId
);
define_id!(
    /// Bir geçiş.
    TransitionId
);
define_id!(
    /// Bir efekt örneği.
    EffectId
);
define_id!(
    /// Bir işaretçi.
    MarkerId
);
define_id!(
    /// Bir ses bus'ı (alt miks).
    BusId
);
define_id!(
    /// İç içe sekansa çevirmeden birlikte seçilip taşınan klip grubu.
    GroupId
);
define_id!(
    /// Kütüphanedeki bir alt klip (kaynağın I / O aralığı).
    SubclipId
);
