//! Moving the data files to another folder.
/// Copy the profile files that the new folder does not have yet.
pub fn copy_data_files(
    slugs: &[String],
    from: &std::path::Path,
    to: &std::path::Path,
) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for slug in slugs {
        let folder = std::path::Path::new(super::FOLDER).join(slug);
        let source = from.join(&folder);
        if source.is_dir() {
            copy_missing(&source, &to.join(folder))?;
        }
    }
    Ok(())
}

fn copy_missing(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_missing(&entry.path(), &target)?;
        // A reference copy only holds for the folder it was made in
        } else if !target.exists() && entry.file_name() != super::BASE_FILE {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_files_follow_the_folder_without_overwriting() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("oxycash_dir_{}", std::process::id()));
        let (from, to) = (root.join("from"), root.join("to"));
        let (a, b) = ("profiles/a/2026/01.json", "profiles/b/config.json");
        std::fs::create_dir_all(from.join("profiles/a/2026"))?;
        std::fs::create_dir_all(from.join("profiles/b"))?;
        std::fs::create_dir_all(to.join("profiles/b"))?;
        std::fs::write(from.join(a), "old a")?;
        std::fs::write(from.join(b), "old b")?;
        std::fs::write(to.join(b), "kept")?;
        copy_data_files(&["a".into(), "b".into()], &from, &to)?;
        assert_eq!(std::fs::read_to_string(to.join(a))?, "old a");
        assert_eq!(std::fs::read_to_string(to.join(b))?, "kept");
        std::fs::remove_dir_all(root)
    }
}
