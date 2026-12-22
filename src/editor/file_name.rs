//! The names that the libraries give to their files.

/// `name` without the spaces around it, if that can be the name of a file.
pub fn file_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    let forbidden = |c: char| c.is_control() || "<>:\"/\\|?*".contains(c);
    if name.is_empty() || name.ends_with('.') || name.contains(forbidden) {
        return Err(format!("\"{name}\" cannot be the name of a file."));
    }
    Ok(name)
}
