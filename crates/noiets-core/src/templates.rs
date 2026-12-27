use std::path::{Component, Path};

use crate::storage::markdown;

pub const TEMPLATES: &str = ".templates";

pub fn is_template(path: &Path) -> bool {
    let mut parts = path.components();
    matches!(parts.next(), Some(Component::Normal(name)) if name == TEMPLATES)
        && matches!(parts.next(), Some(Component::Normal(name))
            if !name.as_encoded_bytes().starts_with(b".") && !name.as_encoded_bytes().contains(&0))
        && parts.next().is_none()
        && markdown(path)
}

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
pub(crate) mod native;
