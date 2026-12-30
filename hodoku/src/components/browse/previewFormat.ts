export const textFile = /\.(txt|md|log|ini|cfg|csv|json|xml|html?|css|js|jsx|tsx?|rs|py|c|cpp|h|java|toml|ya?ml|srt|ass|nfo|sh|bat|ps1)$/i;
const imageFile = /\.(png|jpe?g|gif|webp|bmp|ico)$/i;
export const supportsPreview = (name: string) => textFile.test(name) || imageFile.test(name);

export function decodeText(data: ArrayBuffer) {
  const bytes = new Uint8Array(data);
  if (bytes[0] === 255 && bytes[1] === 254) return new TextDecoder("utf-16le").decode(bytes);
  if (bytes[0] === 254 && bytes[1] === 255) return new TextDecoder("utf-16be").decode(bytes);
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes, { stream: bytes.length === 1048576 });
  } catch {
    return new TextDecoder("shift-jis").decode(bytes);
  }
}

// Inspect the raster header before asking WebView to decode any pixels.
export function rasterType(data: ArrayBuffer) {
  const view = new DataView(data);
  const byte = (i: number) => view.getUint8(i);
  const word = (i: number) => view.getUint16(i, true);
  const tag = (i: number) => String.fromCharCode(...new Uint8Array(data, i, 4));
  function bounded(type: string, width: number, height: number) {
    if (width <= 0 || height <= 0 || width * height > 16_777_216 || Math.max(width, height) > 16384) {
      throw new Error("Image dimensions exceed the preview limit.");
    }
    return "image/" + type;
  }
  if (view.getUint32(0) === 0x89504e47 && tag(12) === "IHDR") {
    return bounded("png", view.getUint32(16), view.getUint32(20));
  }
  if (tag(0) === "GIF8") return bounded("gif", word(6), word(8));
  if (word(0) === 0x4d42) {
    if (view.getUint32(14, true) === 12) return bounded("bmp", word(18), word(20));
    return bounded("bmp", view.getInt32(18, true), Math.abs(view.getInt32(22, true)));
  }
  if (word(0) === 0 && word(2) === 1 && word(4) > 0 && word(4) <= 64) {
    for (let i = 0; i < word(4); i++) {
      const offset = view.getUint32(18 + i * 16, true);
      const png = view.getUint32(offset) === 0x89504e47;
      const w = view.getUint32(offset + (png ? 16 : 4), !png);
      const h = view.getUint32(offset + (png ? 20 : 8), !png);
      if (w > 256 || h > 512) throw new Error("Invalid icon dimensions.");
    }
    return "image/x-icon";
  }
  if (tag(0) === "RIFF" && tag(8) === "WEBP") {
    if (tag(12) === "VP8X") return bounded("webp", 1 + word(24) + byte(26) * 65536, 1 + word(27) + byte(29) * 65536);
    if (tag(12) === "VP8 ") return bounded("webp", word(26) & 16383, word(28) & 16383);
    if (tag(12) === "VP8L") return bounded("webp", 1 + (word(21) & 16383), 1 + ((view.getUint32(21, true) >>> 14) & 16383));
  }
  if (view.getUint16(0) === 0xffd8) {
    for (let i = 2; i + 8 < data.byteLength && byte(i) === 255;) {
      if (byte(i + 1) === 255) { i++; continue; }
      if ([192, 193, 194].includes(byte(i + 1))) {
        return bounded("jpeg", view.getUint16(i + 7), view.getUint16(i + 5));
      }
      i += 2 + view.getUint16(i + 2);
    }
  }
  throw new Error("Unsupported image data.");
}
