//! File type detection and categorization.

use std::path::Path;

/// Categories of files that Isolate can render.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileCategory {
    /// Plain text files (.txt, .md, .csv, .log, .json, .xml, .yaml, etc.)
    PlainText,
    /// PDF documents
    Pdf,
    /// Images (PNG, JPG, GIF, SVG, WebP, BMP, etc.)
    Image,
    /// MS Office documents requiring LibreOffice conversion (.docx, .xlsx, .pptx, .doc, .xls, .ppt)
    Office,
    /// LibreOffice formats (.odt, .ods, .odp)
    OpenDocument,
    /// Multimedia (video/audio: mp4, mp3, webm, ogg, etc.)
    Multimedia,
    /// Archive files (ZIP, tar.gz, etc.)
    Archive,
    /// Unknown/unsupported file type
    Unknown,
}

impl FileCategory {
    /// Detect file category from file extension.
    pub fn from_path(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();

        match ext.as_str() {
            // Plain text
            "txt" | "md" | "markdown" | "csv" | "tsv" | "log" | "json" | "xml" | "yaml"
            | "yml" | "toml" | "ini" | "cfg" | "conf" | "sh" | "bash" | "zsh" | "fish"
            | "py" | "rs" | "js" | "ts" | "jsx" | "tsx" | "html" | "htm" | "css" | "scss"
            | "sass" | "less" | "c" | "cpp" | "h" | "hpp" | "java" | "kt" | "go" | "rb"
            | "php" | "swift" | "m" | "r" | "sql" | "tex" | "latex" | "rtf" | "env"
            | "gitignore" | "dockerignore" | "makefile" | "cmake" => Self::PlainText,

            // PDF
            "pdf" => Self::Pdf,

            // Images
            "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "bmp" | "ico" | "tiff"
            | "tif" | "avif" | "heic" | "heif" => Self::Image,

            // MS Office
            "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "docm" | "xlsm" | "pptm" => {
                Self::Office
            }

            // OpenDocument
            "odt" | "ods" | "odp" | "odg" | "odf" => Self::OpenDocument,

            // Multimedia
            "mp4" | "webm" | "ogv" | "avi" | "mkv" | "mov" | "mp3" | "ogg" | "wav" | "flac"
            | "aac" | "m4a" | "wma" | "opus" => Self::Multimedia,

            // Archives
            "zip" | "tar" | "gz" | "bz2" | "xz" | "7z" | "rar" | "tar.gz" | "tgz" => {
                Self::Archive
            }

            _ => Self::Unknown,
        }
    }

    /// Returns a human-readable label for this file category.
    pub fn label(&self) -> &'static str {
        match self {
            Self::PlainText => "Plain Text",
            Self::Pdf => "PDF Document",
            Self::Image => "Image",
            Self::Office => "MS Office Document",
            Self::OpenDocument => "OpenDocument",
            Self::Multimedia => "Multimedia",
            Self::Archive => "Archive",
            Self::Unknown => "Unknown",
        }
    }

    /// Whether this category requires LibreOffice for conversion.
    pub fn needs_libreoffice(&self) -> bool {
        matches!(self, Self::Office | Self::OpenDocument)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_detect_plain_text() {
        assert_eq!(
            FileCategory::from_path(&PathBuf::from("readme.txt")),
            FileCategory::PlainText
        );
        assert_eq!(
            FileCategory::from_path(&PathBuf::from("script.py")),
            FileCategory::PlainText
        );
        assert_eq!(
            FileCategory::from_path(&PathBuf::from("data.json")),
            FileCategory::PlainText
        );
    }

    #[test]
    fn test_detect_pdf() {
        assert_eq!(
            FileCategory::from_path(&PathBuf::from("document.pdf")),
            FileCategory::Pdf
        );
        assert_eq!(
            FileCategory::from_path(&PathBuf::from("REPORT.PDF")),
            FileCategory::Pdf
        );
    }

    #[test]
    fn test_detect_image() {
        assert_eq!(
            FileCategory::from_path(&PathBuf::from("photo.png")),
            FileCategory::Image
        );
        assert_eq!(
            FileCategory::from_path(&PathBuf::from("image.jpg")),
            FileCategory::Image
        );
        assert_eq!(
            FileCategory::from_path(&PathBuf::from("icon.svg")),
            FileCategory::Image
        );
    }

    #[test]
    fn test_detect_office() {
        assert_eq!(
            FileCategory::from_path(&PathBuf::from("report.docx")),
            FileCategory::Office
        );
        assert_eq!(
            FileCategory::from_path(&PathBuf::from("data.xlsx")),
            FileCategory::Office
        );
        assert_eq!(
            FileCategory::from_path(&PathBuf::from("slides.pptx")),
            FileCategory::Office
        );
    }

    #[test]
    fn test_detect_multimedia() {
        assert_eq!(
            FileCategory::from_path(&PathBuf::from("video.mp4")),
            FileCategory::Multimedia
        );
        assert_eq!(
            FileCategory::from_path(&PathBuf::from("song.mp3")),
            FileCategory::Multimedia
        );
    }

    #[test]
    fn test_detect_archive() {
        assert_eq!(
            FileCategory::from_path(&PathBuf::from("files.zip")),
            FileCategory::Archive
        );
    }

    #[test]
    fn test_detect_unknown() {
        assert_eq!(
            FileCategory::from_path(&PathBuf::from("file.xyz")),
            FileCategory::Unknown
        );
    }

    #[test]
    fn test_needs_libreoffice() {
        assert!(FileCategory::Office.needs_libreoffice());
        assert!(FileCategory::OpenDocument.needs_libreoffice());
        assert!(!FileCategory::Pdf.needs_libreoffice());
        assert!(!FileCategory::PlainText.needs_libreoffice());
    }
}
