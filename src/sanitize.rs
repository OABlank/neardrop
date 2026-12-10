/// Turn an untrusted filename into a single safe path component.
pub fn file_name(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches(|c: char| c == '"' || c == '\'');
    // Split on both separators so a Windows path is safe even if this runs on Linux.
    let base = trimmed
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty() && *part != "." && *part != "..")
        .unwrap_or("file");
    let mut cleaned = String::new();
    for c in base.chars() {
        if c.is_control() || c == '/' || c == '\\' || c == ':' {
            cleaned.push('_');
        } else {
            cleaned.push(c);
        }
    }
    let cleaned = cleaned
        .trim_matches(|c: char| c == '.' || c == ' ')
        .to_string();
    let cleaned = if cleaned.is_empty() {
        "file".to_string()
    } else {
        cleaned
    };
    let (stem, ext) = split_ext(&cleaned);
    let stem = de_reserve(stem);
    let mut name = if ext.is_empty() {
        stem
    } else {
        format!("{stem}.{ext}")
    };
    // Windows MAX_PATH components are happier well under 255.
    if name.len() > 180 {
        let (stem, ext) = split_ext(&name);
        let keep = 160.min(stem.len());
        let stem = &stem[..keep];
        name = if ext.is_empty() {
            stem.to_string()
        } else {
            format!("{stem}.{ext}")
        };
    }
    name
}

/// Zip entry name: one or more safe components, forward slashes, no `..`.
pub fn zip_name(raw: &str) -> String {
    let mut parts = Vec::new();
    for part in raw.split(['/', '\\']) {
        if part.is_empty() || part == "." || part == ".." {
            continue;
        }
        parts.push(file_name(part));
    }
    if parts.is_empty() {
        "file".to_string()
    } else {
        parts.join("/")
    }
}

fn split_ext(name: &str) -> (&str, &str) {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 12 && !ext.contains(' ') => {
            (stem, ext)
        }
        _ => (name, ""),
    }
}

fn de_reserve(stem: &str) -> String {
    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if RESERVED.contains(&stem.to_ascii_uppercase().as_str()) {
        format!("{stem}_")
    } else {
        stem.to_string()
    }
}

/// Pick a non-existing path inside `dir` for `name`.
pub fn unique_path(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let safe = file_name(name);
    let candidate = dir.join(&safe);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, ext) = split_ext(&safe);
    for n in 2..10_000 {
        let next = if ext.is_empty() {
            format!("{stem} ({n})")
        } else {
            format!("{stem} ({n}).{ext}")
        };
        let path = dir.join(next);
        if !path.exists() {
            return path;
        }
    }
    dir.join(format!("{stem}-{}", &crate::util::random_hex(4)))
}

pub fn extension_for_mime(mime: &str) -> &'static str {
    match mime.split(';').next().unwrap_or("").trim() {
        "image/jpeg" => ".jpg",
        "image/png" => ".png",
        "image/gif" => ".gif",
        "image/webp" => ".webp",
        "image/heic" | "image/heif" => ".heic",
        "video/mp4" => ".mp4",
        "video/quicktime" => ".mov",
        "application/pdf" => ".pdf",
        "text/plain" => ".txt",
        _ => ".bin",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_traversal() {
        assert_eq!(file_name("../../etc/passwd"), "passwd");
        assert_eq!(file_name(r"..\..\windows\system32\evil.exe"), "evil.exe");
        assert_eq!(file_name(".."), "file");
        assert_eq!(file_name(""), "file");
        assert_eq!(file_name("CON"), "CON_");
        assert_eq!(file_name("com1.txt"), "com1_.txt");
        assert_eq!(file_name("фото.jpg"), "фото.jpg");
        assert_eq!(zip_name("a/../../b/c.txt"), "a/b/c.txt");
    }
}
