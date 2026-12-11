//! The hash of the layout of the types that an app and its module share.

/// The hash of `(size, alignment)` pairs, in order: FNV-1a of each as eight bytes, low byte first,
/// as the C++ and the old bindings do. A module and its app give each other this for the types
/// that they both use, so that one that was changed since the other was built is noticed.
///
/// It only sees sizes and alignments: a field that changed to another of the same size does not
/// change it.
pub const fn layout_hash(layouts: &[(usize, usize)]) -> u64 {
    const fn mix(mut hash: u64, value: u64) -> u64 {
        let mut byte = 0;

        while byte < 8 {
            hash = (hash ^ ((value >> (byte * 8)) & 0xFF)).wrapping_mul(1_099_511_628_211);
            byte += 1;
        }

        hash
    }

    let mut hash: u64 = 14_695_981_039_346_656_037;
    let mut at = 0;

    while at < layouts.len() {
        hash = mix(hash, layouts[at].0 as u64);
        hash = mix(hash, layouts[at].1 as u64);
        at += 1;
    }

    hash
}

/// [`layout_hash`] of the types given, as a constant: `layout_hash!(Store, Settings)`.
#[macro_export]
macro_rules! layout_hash {
    ($($type:ty),* $(,)?) => {
        $crate::layout_hash(&[$((::std::mem::size_of::<$type>(), ::std::mem::align_of::<$type>())),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_is_that_of_the_cpp_and_the_old_bindings() {
        assert_eq!(layout_hash(&[]), 14_695_981_039_346_656_037);
        assert_eq!(layout_hash(&[(4, 4), (8, 8)]), 1_285_882_993_202_171_429);
        assert_eq!(crate::layout_hash!(u32, u64), 1_285_882_993_202_171_429);
        assert_eq!(crate::layout_hash!(), layout_hash(&[]));
    }

    #[test]
    fn the_order_and_the_sizes_matter() {
        const FIRST: u64 = crate::layout_hash!(u32, u64);

        assert_ne!(FIRST, crate::layout_hash!(u64, u32));
        assert_ne!(FIRST, crate::layout_hash!(u32, u32));
        assert_ne!(crate::layout_hash!(u8), crate::layout_hash!(u16));
    }
}
