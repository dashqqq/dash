//! What sort of file a name stands for.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FileKind {
    Picture,
    Video,
    Music,
    Document,
    Archive,
    Program,
}

impl FileKind {
    pub const ALL: [Self; 6] = [
        Self::Picture,
        Self::Video,
        Self::Music,
        Self::Document,
        Self::Archive,
        Self::Program,
    ];

    /// `None` if the name does not say.
    pub fn of(path: &str) -> Option<Self> {
        let name = path.rsplit(['\\', '/']).next().unwrap_or_default();
        // Windows ignores dots and spaces at the end of a name.
        let name = name.trim_end_matches(['.', ' ']);
        let (_, kind) = name.rsplit_once('.')?;
        Some(match kind.to_ascii_lowercase().as_str() {
            "avif" | "bmp" | "gif" | "heic" | "jpeg" | "jpg" | "png" | "svg" | "tif" | "tiff"
            | "webp" => Self::Picture,
            "avi" | "m4v" | "mkv" | "mov" | "mp4" | "mpeg" | "mpg" | "webm" | "wmv" => Self::Video,
            "aac" | "flac" | "m4a" | "mp3" | "ogg" | "opus" | "wav" | "wma" => Self::Music,
            "csv" | "doc" | "docx" | "epub" | "md" | "odp" | "ods" | "odt" | "pdf" | "ppt"
            | "pptx" | "rtf" | "txt" | "xls" | "xlsx" => Self::Document,
            "7z" | "bz2" | "gz" | "iso" | "rar" | "tar" | "tgz" | "xz" | "zip" | "zst" => {
                Self::Archive
            }
            "appx" | "bat" | "cmd" | "exe" | "jar" | "msi" | "msix" | "ps1" => Self::Program,
            _ => return None,
        })
    }

    /// For a folder, and for a list.
    pub fn name(self) -> &'static str {
        match self {
            Self::Picture => "Pictures",
            Self::Video => "Videos",
            Self::Music => "Music",
            Self::Document => "Documents",
            Self::Archive => "Archives",
            Self::Program => "Programs",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_of_the_name_decides() {
        for (path, kind) in [
            ("C:\\d\\a.PNG", Some(FileKind::Picture)),
            ("a.tar.gz", Some(FileKind::Archive)),
            ("a.pdf.exe. ", Some(FileKind::Program)),
            ("C:\\some.zip\\readme", None),
            ("a", None),
        ] {
            assert_eq!(FileKind::of(path), kind, "{path}");
        }
    }
}
