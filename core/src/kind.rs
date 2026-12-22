/// Dateiarten, nach denen gefiltert und mit denen die passende Ansicht gewählt wird.
pub const KINDS: &[(&str, &[&str])] = &[
    ("pdf", &["pdf"]),
    ("mail", &["eml", "emlx"]),
    ("text", &["txt", "md", "markdown", "rtf", "rtfd", "doc", "docx", "odt", "pages", "tex", "epub", "log"]),
    ("table", &["xls", "xlsx", "xlsm", "xlsb", "csv", "tsv", "numbers", "ods"]),
    ("slides", &["ppt", "pptx", "key", "odp"]),
    ("image", &["jpg", "jpeg", "png", "gif", "heic", "heif", "tif", "tiff", "bmp", "webp", "svg", "avif", "psd", "ai",
        "raw", "cr2", "cr3", "nef", "arw", "dng", "afphoto", "afdesign", "icns"]),
    ("video", &["mp4", "mov", "m4v", "avi", "mkv", "webm", "mpg", "mpeg"]),
    ("audio", &["mp3", "m4a", "wav", "aif", "aiff", "flac", "aac", "ogg"]),
    ("archive", &["zip", "tar", "gz", "tgz", "7z", "rar", "dmg", "iso", "pkg"]),
    ("code", CODE),
];

pub const CODE: &[&str] = &["rs", "swift", "js", "mjs", "ts", "jsx", "tsx", "py", "rb", "go", "c", "h", "cpp", "hpp",
    "cs", "java", "kt", "php", "html", "htm", "css", "scss", "json", "xml", "yaml", "yml", "toml", "ini", "sh", "sql",
    "ino", "lua", "pl", "r", "bat", "ps1", "gradle", "conf", "plist", "svelte", "vue"];

pub fn kind_of(ext: &str) -> &'static str {
    KINDS.iter().find(|(_, list)| list.contains(&ext)).map_or("other", |(kind, _)| kind)
}

pub fn ext_of(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 12 => ext.to_lowercase(),
        _ => String::new(),
    }
}

pub fn mime_of(ext: &str) -> &'static str {
    match ext {
        "pdf" => "application/pdf",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "heic" | "heif" => "image/heic",
        "avif" => "image/avif",
        "icns" => "image/icns",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "m4a" | "aac" => "audio/mp4",
        "wav" => "audio/wav",
        "aif" | "aiff" => "audio/aiff",
        "flac" => "audio/flac",
        "ogg" => "audio/ogg",
        _ => "application/octet-stream",
    }
}

/// Gehört der Pfad zum Postfach von Apple Mail? Dort wird nur gelesen, und nur Nachrichten mit Anhang erscheinen in der App.
pub fn in_mailbox(path: &str) -> bool {
    path.contains("/Library/Mail/") || path.ends_with("/Library/Mail")
}
