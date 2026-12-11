//! What the launcher calls the app: the name of its executable, as `<name>.desktop`.

/// The name of the executable of this process, without its folder and extension.
pub fn app_id() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "elegance".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_is_the_name_of_the_executable_and_never_empty() {
        let id = app_id();

        assert!(!id.is_empty());
        assert!(!id.contains('/'));
    }
}
