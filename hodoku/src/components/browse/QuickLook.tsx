import { useEffect, useState } from "react";
import { api } from "../../api";
import { Button } from "../Button";

import { decodeText, rasterType, textFile } from "./previewFormat";

interface PreviewProps {
  archivePath: string;
  index: number;
  name: string;
  size: number;
  large: boolean;
  manual: boolean;
}

export function QuickLook({ archivePath, index, name, size, large, manual }: PreviewProps) {
  const text = textFile.test(name);
  const [request, setRequest] = useState<{ password?: string } | null>(manual && !large ? null : {});
  const [result, setResult] = useState<{ content?: string; error?: string }>({});
  useEffect(() => {
    if (!request) return;
    let active = true;
    const timer = window.setTimeout(async () => {
      try {
        const bytes = await api.previewEntry(archivePath, index, text, request.password);
        if (!active) return;
        if (text) setResult({ content: decodeText(bytes) });
        else {
          const reader = new FileReader();
          reader.onload = () => { if (active) setResult({ content: String(reader.result) }); };
          reader.onerror = () => { if (active) setResult({ error: "Cannot read this image." }); };
          reader.readAsDataURL(new Blob([bytes], { type: rasterType(bytes) }));
        }
      } catch (error) {
        if (active) setResult({ error: String(error) });
      }
    }, 140);
    return () => { active = false; window.clearTimeout(timer); };
  }, [archivePath, index, request, text]);
  if (!request) return <Button size="sm" onClick={() => setRequest({})}>Load Preview</Button>;
  if (result.error === "locked") return (
    <form className="flex flex-col gap-2 text-xs" onSubmit={(event) => {
      event.preventDefault();
      const password = String(new FormData(event.currentTarget).get("password"));
      setResult({});
      setRequest({ password });
    }}>
      {request.password ? "Incorrect password" : "Locked"}
      <input type="password" autoComplete="off" className="rounded border border-line bg-control p-2" required name="password" aria-label="Preview Password" />
      <Button type="submit" size="sm">Unlock</Button>
    </form>
  );
  if (result.error) return <p className="text-xs text-fg-muted break-words">{result.error}</p>;
  if (result.content === undefined) return <p className="text-xs text-fg-muted">Loading preview…</p>;
  return text ? (
    <div className="min-w-0">
      {size > 1048576 && <p className="text-xs text-fg-muted">First 1 MB</p>}
      <pre className={("select-text whitespace-pre-wrap break-all overflow-auto rounded-lg bg-control p-3 font-mono text-xs ") + (large ? "max-h-[70vh]" : "max-h-60")}>{result.content}</pre>
    </div>
  ) : (
    <img alt={name} src={result.content} onError={() => setResult({ error: "Cannot decode this image." })}
      className={large ? "mx-auto max-h-[70vh] max-w-full object-contain" : "max-h-60 w-full object-contain"} />
  );
}
