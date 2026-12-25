/**
 * Generates Hodoku's app icon assets from the shared dark rounded tile and unfolded-furoshiki
 * glyph in Murasaki purple (#c9a0e0 on #111111 with #404040 outline).
 *
 * Uses installed Chrome or Edge in headless mode so no npm dependencies are required.
 * Produces:
 *   - hodoku/public/favicon.svg
 *   - hodoku/src-tauri/icons/source.svg
 *   - hodoku/src-tauri/icons/icon.png (1024x1024)
 *   - hodoku/src-tauri/icons/32x32.png, 64x64.png, 128x128.png, 128x128@2x.png
 *   - hodoku/src-tauri/icons/icon.ico (PNG-frame ICO: 16, 24, 32, 48, 64, 128, 256 px)
 *   - Windows Store logos (StoreLogo.png, Square*Logo.png)
 *   - Optional contact sheet preview when --preview <path> is supplied
 */

import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const ICONS_DIR = join(ROOT, "hodoku", "src-tauri", "icons");
const DELETE_ICON_DIR = join(ROOT, "hodoku", "resources", "icons");
const PUBLIC_DIR = join(ROOT, "hodoku", "public");

const BROWSER_CANDIDATES = [
  "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
  "C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe",
  "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
  "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe",
];

function findBrowser() {
  for (const candidate of BROWSER_CANDIDATES) {
    if (existsSync(candidate)) return candidate;
  }
  throw new Error("Could not find Chrome or Edge to rasterize icons.");
}

function parsePreviewArg() {
  const idx = process.argv.indexOf("--preview");
  return idx !== -1 && process.argv[idx + 1] ? resolve(process.argv[idx + 1]) : null;
}

/**
 * Builds the 1024x1024 SVG artwork. Optical stroke overrides keep 16, 24, and 32 px crisp.
 */
function buildIconSvg(size = 1024, options = {}) {
  const strokeWidth = options.strokeWidth ?? 62;
  const tileBorderWidth = options.tileBorderWidth ?? 12;
  const arrowBottomY = options.arrowBottomY ?? 508;
  const arrowTopY = options.arrowTopY ?? 198;
  const deleteBadge = options.deleteDot
    ? `\n  <circle cx="804" cy="220" r="210" fill="#111111"/>\n  <circle cx="804" cy="220" r="165" fill="#ff6467"/>`
    : "";

  return `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 1024 1024">
  <!-- Hodoku app icon: Unfolded furoshiki cloth with rising arrow in Murasaki purple on the shared dark tile. -->
  <rect x="64" y="64" width="896" height="896" rx="200" fill="#111111"/>
  <rect x="64" y="64" width="896" height="896" rx="200" fill="none" stroke="#404040" stroke-width="${tileBorderWidth}"/>
  <g fill="none" stroke="#c9a0e0" stroke-width="${strokeWidth}" stroke-linecap="round" stroke-linejoin="round">
    <path d="M512 832 L196 632 C262 630 330 600 370 554"/>
    <path d="M512 832 L828 632 C762 630 694 600 654 554"/>
    <path d="M370 554 L512 648 L654 554"/>
    <path d="M512 648 L512 832"/>
    <path d="M512 ${arrowBottomY} L512 ${arrowTopY}"/>
    <path d="M388 ${arrowTopY + 124} L512 ${arrowTopY} L636 ${arrowTopY + 124}"/>
  </g>${deleteBadge}
</svg>
`;
}

function opticalOptionsForSize(pixels) {
  if (pixels <= 16) {
    return { strokeWidth: 86, tileBorderWidth: 24, arrowBottomY: 492, arrowTopY: 190 };
  }
  if (pixels <= 24) {
    return { strokeWidth: 74, tileBorderWidth: 18, arrowBottomY: 498, arrowTopY: 194 };
  }
  if (pixels <= 32) {
    return { strokeWidth: 68, tileBorderWidth: 14, arrowBottomY: 504, arrowTopY: 196 };
  }
  return {};
}

function renderSvgToPng(browser, tmpDir, svg, width, height, outPath) {
  const htmlPath = join(tmpDir, `render-${width}x${height}-${Math.random().toString(16).slice(2)}.html`);
  const html = `<!doctype html><html><head><style>
    html, body { margin: 0; padding: 0; background: transparent; overflow: hidden; }
    svg { display: block; width: ${width}px; height: ${height}px; }
  </style></head><body>${svg}</body></html>`;
  writeFileSync(htmlPath, html, "utf8");
  execFileSync(
    browser,
    [
      "--headless=new",
      "--disable-gpu",
      "--hide-scrollbars",
      "--default-background-color=00000000",
      `--window-size=${width},${height}`,
      `--screenshot=${outPath}`,
      pathToFileURL(htmlPath).href,
    ],
    { stdio: "pipe" }
  );
}

function renderHtmlToPng(browser, tmpDir, html, width, height, outPath) {
  const htmlPath = join(tmpDir, `sheet-${Math.random().toString(16).slice(2)}.html`);
  writeFileSync(htmlPath, html, "utf8");
  execFileSync(
    browser,
    [
      "--headless=new",
      "--disable-gpu",
      "--hide-scrollbars",
      `--window-size=${width},${height}`,
      `--screenshot=${outPath}`,
      pathToFileURL(htmlPath).href,
    ],
    { stdio: "pipe" }
  );
}

/** Packs PNG frames into a Windows Vista+ multi-size ICO file. */
function icoFromPngs(frames) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(frames.length, 4);

  const entries = [];
  let offset = 6 + 16 * frames.length;
  for (const { pixels, png } of frames) {
    const entry = Buffer.alloc(16);
    entry.writeUInt8(pixels >= 256 ? 0 : pixels, 0);
    entry.writeUInt8(pixels >= 256 ? 0 : pixels, 1);
    entry.writeUInt8(0, 2);
    entry.writeUInt8(0, 3);
    entry.writeUInt16LE(1, 4);
    entry.writeUInt16LE(32, 6);
    entry.writeUInt32LE(png.length, 8);
    entry.writeUInt32LE(offset, 12);
    entries.push(entry);
    offset += png.length;
  }
  return Buffer.concat([header, ...entries, ...frames.map((frame) => frame.png)]);
}

function dataUrlPng(path) {
  return `data:image/png;base64,${readFileSync(path).toString("base64")}`;
}

function main() {
  const browser = findBrowser();
  const previewPath = parsePreviewArg();
  const tmpDir = mkdtempSync(join(tmpdir(), "hodoku-icons-"));

  try {
    mkdirSync(ICONS_DIR, { recursive: true });
    mkdirSync(PUBLIC_DIR, { recursive: true });

    const sourceSvg = buildIconSvg(1024);
    writeFileSync(join(ICONS_DIR, "source.svg"), sourceSvg, "utf8");
    writeFileSync(join(PUBLIC_DIR, "favicon.svg"), sourceSvg, "utf8");

    const pngOutputs = [
      ["icon.png", 1024],
      ["32x32.png", 32],
      ["64x64.png", 64],
      ["128x128.png", 128],
      ["128x128@2x.png", 256],
      ["StoreLogo.png", 50],
      ["Square30x30Logo.png", 30],
      ["Square44x44Logo.png", 44],
      ["Square71x71Logo.png", 71],
      ["Square89x89Logo.png", 89],
      ["Square107x107Logo.png", 107],
      ["Square142x142Logo.png", 142],
      ["Square150x150Logo.png", 150],
      ["Square284x284Logo.png", 284],
      ["Square310x310Logo.png", 310],
    ];

    for (const [filename, pixels] of pngOutputs) {
      const svg = buildIconSvg(pixels, opticalOptionsForSize(pixels));
      renderSvgToPng(browser, tmpDir, svg, pixels, pixels, join(ICONS_DIR, filename));
    }

    const icoSizes = [16, 24, 32, 48, 64, 128, 256];
    const icoFrames = [];
    const icoPaths = new Map();
    for (const pixels of icoSizes) {
      const outPath = join(tmpDir, `ico-${pixels}.png`);
      const svg = buildIconSvg(pixels, opticalOptionsForSize(pixels));
      renderSvgToPng(browser, tmpDir, svg, pixels, pixels, outPath);
      icoFrames.push({ pixels, png: readFileSync(outPath) });
      icoPaths.set(pixels, outPath);
    }
    writeFileSync(join(ICONS_DIR, "icon.ico"), icoFromPngs(icoFrames));

    mkdirSync(DELETE_ICON_DIR, { recursive: true });
    const deleteIcoFrames = [];
    for (const pixels of icoSizes) {
      const outPath = join(tmpDir, `ico-delete-${pixels}.png`);
      const svg = buildIconSvg(pixels, { ...opticalOptionsForSize(pixels), deleteDot: true });
      renderSvgToPng(browser, tmpDir, svg, pixels, pixels, outPath);
      deleteIcoFrames.push({ pixels, png: readFileSync(outPath) });
    }
    writeFileSync(join(DELETE_ICON_DIR, "hodoku-delete.ico"), icoFromPngs(deleteIcoFrames));

    if (previewPath) {
      mkdirSync(dirname(previewPath), { recursive: true });
      const strip = (bg, labelColor) =>
        `<div class="strip" style="background:${bg};color:${labelColor}">` +
        icoSizes
          .map(
            (s) =>
              `<div class="cell"><img src="${dataUrlPng(icoPaths.get(s))}" width="${s}" height="${s}"/><span>${s}px</span></div>`
          )
          .join("") +
        `</div>`;

      const html = `<!doctype html><html><head><style>
        * { box-sizing: border-box; font-family: "Segoe UI Variable Text", "Segoe UI", sans-serif; }
        body { margin: 0; padding: 24px; background: #171717; color: #f5f5f5; }
        h1 { margin: 0 0 4px; font-size: 18px; font-weight: 600; }
        p { margin: 0 0 18px; font-size: 12px; color: #a1a1a1; }
        .strip { display: flex; align-items: flex-end; gap: 24px; padding: 20px 24px; border-radius: 12px; margin-bottom: 14px; border: 1px solid #333; }
        .cell { display: flex; flex-direction: column; align-items: center; gap: 8px; font-size: 11px; }
        .zoom { display: flex; align-items: center; gap: 32px; padding: 18px 24px; background: #202020; border-radius: 12px; border: 1px solid #333; }
        .zoom img { image-rendering: pixelated; border: 1px solid #404040; border-radius: 4px; }
        .swatch { display: inline-flex; align-items: center; gap: 8px; padding: 6px 10px; border-radius: 6px; font-size: 12px; font-weight: 500; margin-right: 10px; }
      </style></head><body>
        <h1>Hodoku App Icon &amp; Murasaki Purple Preview</h1>
        <p>Unfolded furoshiki cloth with rising arrow — optical stroke tuning for 16 px, 24 px, and 32 px</p>
        <div style="margin-bottom: 16px;">
          <span class="swatch" style="background:#7e4a9e;color:#ffffff">Fill #7e4a9e</span>
          <span class="swatch" style="background:#111111;color:#c9a0e0;border:1px solid #404040">Text #c9a0e0</span>
        </div>
        ${strip("#111111", "#a1a1a1")}
        ${strip("#202020", "#a1a1a1")}
        ${strip("#f3f3f3", "#525252")}
        <div class="zoom">
          <div class="cell"><img src="${dataUrlPng(icoPaths.get(16))}" width="64" height="64"/><span>16 px (4x zoomed)</span></div>
          <div class="cell"><img src="${dataUrlPng(icoPaths.get(24))}" width="96" height="96"/><span>24 px (4x zoomed)</span></div>
          <div class="cell"><img src="${dataUrlPng(icoPaths.get(32))}" width="96" height="96"/><span>32 px (3x zoomed)</span></div>
        </div>
      </body></html>`;
      renderHtmlToPng(browser, tmpDir, html, 960, 1340, previewPath);
      console.log(`Wrote preview contact sheet to ${previewPath}`);
    }

    console.log(`Generated ${pngOutputs.length} PNGs, icon.ico (${icoSizes.length} sizes), hodoku-delete.ico (${icoSizes.length} sizes), and source SVGs.`);
  } finally {
    rmSync(tmpDir, { recursive: true, force: true });
  }
}

main();
