import { useEffect, useState } from "react";
import { api, isTauri } from "../../api";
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

const icons = new Map<string, Promise<string>>();

function systemIcon(key: string, extension: string, folder: boolean, size: number) {
  const cached = icons.get(key);
  if (cached) return cached;
  const request = api.browseIcon(extension, folder, size).then((bytes) => {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = size;
    const context = canvas.getContext("2d");
    if (!context) return "";
    context.putImageData(new ImageData(new Uint8ClampedArray(bytes), size, size), 0, 0);
    return canvas.toDataURL();
  }).catch(() => "");
  if (icons.size >= 512) icons.delete(icons.keys().next().value!);
  icons.set(key, request);
  return request;
}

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
  const extension = isDir || !name.includes(".") ? "" : name.slice(name.lastIndexOf(".") + 1).toLowerCase();
  const pixels = (className.includes("size-4 ") ? 16 : 40) * window.devicePixelRatio;
  const size = [16, 32, 48, 64, 96].find((edge) => edge >= pixels) ?? 96;
  const key = (isDir ? "folder:" : "file:" + extension + ":") + size;
  const [icon, setIcon] = useState<{ key: string; url: string }>();
  const folder = Boolean(isDir);
  useEffect(() => {
    if (!isTauri() || isSymlink) return;
    let active = true;
    void systemIcon(key, extension, folder, size).then((url) => {
      if (active && url) setIcon({ key, url });
    });
    return () => { active = false; };
  }, [key, extension, folder, size, isSymlink]);
  if (!isSymlink && icon?.key === key) {
    return <img src={icon.url} alt="" draggable={false} className={className} />;
  }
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
