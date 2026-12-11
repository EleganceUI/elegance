//! Why a module is not loaded, and the check that says so.

use crate::BUILD_ID;
use crate::abi::{ABI_VERSION, MAGIC, ModuleHeader};

/// What was wrong with a file that was asked to be a module. Each says what to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// It has no entry, or what it has is not one of ours.
    NotAModule,
    /// It was made for another version of the interface between a module and an app.
    OtherInterface { module: u32, app: u32 },
    /// Its entry is smaller than this app reads.
    EntryTooSmall { module: u32, app: u32 },
    /// It was built by another compiler, or against another build of Elegance.
    OtherBuild,
    /// It has a copy of Elegance of its own, and not the one that the app runs.
    OtherCopy,
    /// It and the app do not agree on the layout of the types they share.
    OtherTypes,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAModule => f.write_str("this is not a module of Elegance"),
            Self::OtherInterface { module, app } => write!(
                f,
                "the module was made for version {module} of the interface of modules, and this app has {app}: build it again"
            ),
            Self::EntryTooSmall { module, app } => write!(
                f,
                "the entry of the module is {module} bytes, and this app reads {app}: build it again"
            ),
            Self::OtherBuild => f.write_str(
                "the module was built by another compiler, or against another build of Elegance, than this app: build the app and the module together, and restart the app",
            ),
            Self::OtherCopy => f.write_str(
                "the module has a copy of Elegance of its own and not the one that this app runs: build it with the same features as the app, against the one copy of Elegance that the app shares, and restart the app",
            ),
            Self::OtherTypes => f.write_str(
                "the module and the app do not agree on the layout of the types that they share: restart the app",
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// Looks at the start of what a file says is its entry, which is made of numbers that can be read
/// whatever it was built from, and says whether it can be trusted further.
///
/// `app_hash` is that of the types the app shares with the module, 0 for none: the module must have
/// the same, unless one of them has none.
pub fn check_header(header: &ModuleHeader, app_hash: u64) -> Result<(), Refusal> {
    if header.magic != MAGIC {
        return Err(Refusal::NotAModule);
    }

    if header.abi != ABI_VERSION {
        return Err(Refusal::OtherInterface {
            module: header.abi,
            app: ABI_VERSION,
        });
    }

    let expected = size_of::<crate::abi::ModuleEntry>() as u32;

    if header.size < expected {
        return Err(Refusal::EntryTooSmall {
            module: header.size,
            app: expected,
        });
    }

    if header.build_id != BUILD_ID {
        return Err(Refusal::OtherBuild);
    }

    if header.token != elg_core::process_token() {
        return Err(Refusal::OtherCopy);
    }

    if header.app_hash != 0 && app_hash != 0 && header.app_hash != app_hash {
        return Err(Refusal::OtherTypes);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> ModuleHeader {
        ModuleHeader::current(0)
    }

    #[test]
    fn a_header_made_here_is_accepted() {
        assert_eq!(check_header(&good(), 0), Ok(()));
        assert_eq!(check_header(&ModuleHeader::current(7), 7), Ok(()));
    }

    #[test]
    fn what_is_not_ours_is_not_a_module() {
        let mut header = good();

        header.magic ^= 1;

        assert_eq!(check_header(&header, 0), Err(Refusal::NotAModule));
    }

    #[test]
    fn another_interface_is_refused_with_both_versions() {
        let mut header = good();

        header.abi += 1;

        assert_eq!(
            check_header(&header, 0),
            Err(Refusal::OtherInterface {
                module: ABI_VERSION + 1,
                app: ABI_VERSION
            })
        );
    }

    #[test]
    fn an_entry_that_is_too_small_is_refused_before_it_is_read() {
        let mut header = good();

        header.size = 8;

        assert!(matches!(
            check_header(&header, 0),
            Err(Refusal::EntryTooSmall { module: 8, .. })
        ));
    }

    #[test]
    fn another_build_and_another_copy_are_told_apart() {
        let mut other_build = good();
        let mut other_copy = good();

        other_build.build_id ^= 1;
        other_copy.token ^= 1;

        assert_eq!(check_header(&other_build, 0), Err(Refusal::OtherBuild));
        assert_eq!(check_header(&other_copy, 0), Err(Refusal::OtherCopy));
    }

    #[test]
    fn the_types_must_agree_unless_one_side_has_none() {
        assert_eq!(
            check_header(&ModuleHeader::current(7), 8),
            Err(Refusal::OtherTypes)
        );
        assert_eq!(check_header(&ModuleHeader::current(7), 0), Ok(()));
        assert_eq!(check_header(&ModuleHeader::current(0), 8), Ok(()));
    }

    #[test]
    fn every_refusal_says_what_to_do() {
        for refusal in [
            Refusal::NotAModule,
            Refusal::OtherInterface { module: 1, app: 2 },
            Refusal::EntryTooSmall { module: 1, app: 2 },
            Refusal::OtherBuild,
            Refusal::OtherCopy,
            Refusal::OtherTypes,
        ] {
            let message = refusal.to_string();

            assert!(!message.is_empty());
            assert!(!message.contains("{}"), "{message}");
        }
    }
}
