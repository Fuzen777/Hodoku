import {
  File,
  FileArchive,
  FileAudio,
  FileCode,
  FileImage,
  FileText,
  FileVideo,
  Folder,
  Link2,
} from "lucide-react";

const ARCHIVE_EXTS = new Set([
  "zip",
  "cbz",
  "rar",
  "cbr",
  "7z",
  "tar",
  "gz",
  "bz2",
  "xz",
  "zst",
  "iso",
  "cab",
  "wim",
  "tgz",
]);
const IMAGE_EXTS = new Set([
  "png",
  "jpg",
  "jpeg",
  "gif",
  "webp",
  "bmp",
  "svg",
  "ico",
  "avif",
  "tiff",
]);
const AUDIO_EXTS = new Set(["mp3", "flac", "wav", "ogg", "opus", "m4a", "aac", "wma"]);
const VIDEO_EXTS = new Set(["mp4", "mkv", "avi", "mov", "webm", "wmv", "m4v"]);
const TEXT_EXTS = new Set([
  "txt",
  "md",
  "log",
  "pdf",
  "doc",
  "docx",
  "rtf",
  "csv",
  "ini",
  "cfg",
  "toml",
  "sha256",
]);
const CODE_EXTS = new Set([
  "rs",
  "ts",
  "tsx",
  "js",
  "jsx",
  "json",
  "yaml",
  "yml",
  "html",
  "css",
  "py",
  "ps1",
  "sh",
  "xml",
  "sql",
  "c",
  "cpp",
  "h",
  "go",
]);

export function EntryIcon({
  name,
  isDir,
  isSymlink,
  isArchive,
  className = "size-4 shrink-0 text-fg-muted",
}: {
  name: string;
  isDir?: boolean;
  isSymlink?: boolean;
  isArchive?: boolean;
  className?: string;
}) {
  if (isDir) {
    return <Folder className={className.replace("text-fg-muted", "text-fg-secondary")} />;
  }
  if (isSymlink) {
    return <Link2 className={className} />;
  }
  if (isArchive) {
    return <FileArchive className={className.replace("text-fg-muted", "text-accent")} />;
  }
  const dot = name.lastIndexOf(".");
  const ext = dot === -1 ? "" : name.slice(dot + 1).toLowerCase();
  if (ARCHIVE_EXTS.has(ext)) return <FileArchive className={className} />;
  if (IMAGE_EXTS.has(ext)) return <FileImage className={className} />;
  if (AUDIO_EXTS.has(ext)) return <FileAudio className={className} />;
  if (VIDEO_EXTS.has(ext)) return <FileVideo className={className} />;
  if (CODE_EXTS.has(ext)) return <FileCode className={className} />;
  if (TEXT_EXTS.has(ext)) return <FileText className={className} />;
  return <File className={className} />;
}
