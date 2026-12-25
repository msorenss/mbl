// Writes what the Android apps share with the web app, from the web's own sources:
//   design/icons/<name>.svg                       the icons of AppIcon.tsx
//   design/android/drawable/ic_mbl_<name>.xml     the same icons as vector drawables
//   design/android/mbl-ui-locales.json            translations by English text, for MblLocales
// The texts are the lines of design/android/phrases.txt; add a line there and run this again.
// A text the web app does not have is translated in design/android/own-phrases.json, which goes
// first.
// Usage: node scripts/design-export.mjs [--check]
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";

const WEB = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const DESIGN = path.resolve(WEB, "../design");
const NOTE = "Written by web/scripts/design-export.mjs. Do not edit.";
/** The shapes of every icon, as `[tag, attributes]`. */
export function readIcons(source) {
  const icons = new Map();
  const blocks = source.matchAll(
    /((?:(?:case "[a-z-]+"|default):\s*)+)return \(?([\s\S]*?)\)?;/g,
  );
  for (const [, labels, jsx] of blocks) {
    const shapes = [...jsx.matchAll(/<(\w+)\s+([^>]*?)\/>/g)].map(([, tag, text]) => [
      tag,
      Object.fromEntries([...text.matchAll(/([\w-]+)="([^"]*)"/g)].map(([, k, v]) => [k, v])),
    ]);
    // The icon drawn when no other matches is the menu's.
    for (const [, name = "menu"] of labels.matchAll(/case "([a-z-]+)"|default/g))
      icons.set(name, shapes);
  }
  const names = source.slice(0, source.indexOf(";", source.indexOf("type AppIconName")));
  for (const [, name] of names.matchAll(/\| "([a-z-]+)"/g))
    if (!icons.get(name)?.length) throw new Error(`No shapes found for the icon ${name}`);
  return icons;
}

function svg(shapes) {
  const body = shapes
    .map(([tag, attributes]) => {
      const text = Object.entries(attributes).map(([k, v]) => ` ${k}="${v}"`);
      return `  <${tag}${text.join("")}/>\n`;
    })
    .join("");
  return `<!-- ${NOTE} -->
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round">
${body}</svg>
`;
}

/** A shape as path data: vector drawables have nothing but paths. */
export function pathData(tag, a) {
  const n = (key, or = 0) => (a[key] === undefined ? or : Number(a[key]));
  const f = (value) => String(Math.round(value * 1000) / 1000);
  if (tag === "path") return a.d;
  if (tag === "circle") {
    const [r, d] = [f(n("r")), f(2 * n("r"))];
    return `M${f(n("cx") - n("r"))},${f(n("cy"))}a${r},${r} 0 1,0 ${d},0a${r},${r} 0 1,0 -${d},0z`;
  }
  if (tag === "rect") {
    const [x, y, w, h] = [n("x"), n("y"), n("width"), n("height")];
    const r = Math.min(n("rx", n("ry")), w / 2, h / 2);
    if (!r) return `M${f(x)},${f(y)}h${f(w)}v${f(h)}h${f(-w)}z`;
    const corner = (dx, dy) => `a${f(r)},${f(r)} 0 0,1 ${f(dx)},${f(dy)}`;
    const [across, down] = [f(w - 2 * r), f(h - 2 * r)];
    return (
      `M${f(x + r)},${f(y)}h${across}${corner(r, r)}v${down}${corner(-r, r)}` +
      `h-${across}${corner(-r, -r)}v-${down}${corner(r, -r)}z`
    );
  }
  throw new Error(`Cannot draw <${tag}> on Android`);
}

function drawable(shapes) {
  const paths = shapes.map(([tag, a]) => {
    // Compose's Icon and `android:tint` colour the whole drawable, so the colour here is only
    // a stand-in for `currentColor`.
    const fill = a.fill && a.fill !== "none" ? '\n        android:fillColor="#FFFFFFFF"' : "";
    const stroke =
      a.stroke === "none"
        ? ""
        : `
        android:strokeColor="#FFFFFFFF"
        android:strokeWidth="1.85"
        android:strokeLineCap="round"
        android:strokeLineJoin="round"`;
    return `    <path${fill}${stroke}
        android:pathData="${pathData(tag, a)}"/>\n`;
  });
  return `<?xml version="1.0" encoding="utf-8"?>
<!-- ${NOTE} -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="24dp"
    android:height="24dp"
    android:viewportWidth="24"
    android:viewportHeight="24">
${paths.join("")}</vector>
`;
}

/** The web's own lookup, so a text reads the same in every app. */
async function translations(phrases, own) {
  const vite = await createServer({
    root: WEB,
    logLevel: "error",
    appType: "custom",
    server: { middlewareMode: true, hmr: false },
    optimizeDeps: { noDiscovery: true },
  });
  try {
    const i18n = await vite.ssrLoadModule("/src/i18n/index.ts");
    await Promise.all([i18n.loadLocaleTables(), i18n.loadPhraseEngine()]);
    const locales = i18n.SUPPORTED_LOCALES.map((l) => [l.code, l.nativeName]);
    const table = new Map(
      phrases.map((phrase) => [
        phrase,
        locales
          .slice(1)
          .map(([code]) => own[phrase]?.[code] ?? i18n.translateText(phrase, code)),
      ]),
    );
    return { locales, table };
  } finally {
    await vite.close();
  }
}

async function outputs() {
  const files = new Map();
  const icons = readIcons(
    fs.readFileSync(path.join(WEB, "src/components/ui/AppIcon.tsx"), "utf8"),
  );
  for (const [name, shapes] of icons) {
    files.set(`icons/${name}.svg`, svg(shapes));
    files.set(`android/drawable/ic_mbl_${name.replaceAll("-", "_")}.xml`, drawable(shapes));
  }
  const lines = fs
    .readFileSync(path.join(DESIGN, "android/phrases.txt"), "utf8")
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith("#"));
  const sameWord = new Set(lines.filter((l) => l.startsWith("= ")).map((l) => l.slice(2)));
  const phrases = lines.map((line) => line.replace(/^= /, ""));
  const twice = phrases.filter((phrase, i) => phrases.indexOf(phrase) !== i);
  if (twice.length) throw new Error(`Twice in phrases.txt: ${twice.join(", ")}`);
  const own = JSON.parse(fs.readFileSync(path.join(DESIGN, "android/own-phrases.json"), "utf8"));
  const { locales, table } = await translations(phrases, own);
  // A language may well use the English word, but hardly most of them.
  const missing = phrases.filter(
    (phrase) =>
      !sameWord.has(phrase) &&
      table.get(phrase).filter((t) => t === phrase).length > locales.length / 2,
  );
  // The web app can put a text together from parts it knows; a word left in English in languages
  // this different means that it did not know them all. What follows a placeholder directly, as in
  // "{0}connect", is part of an address and stays.
  const [sv, ru] = ["sv", "ru"].map((l) => locales.findIndex(([code]) => code === l) - 1);
  const half = phrases.filter((phrase) => {
    const words = new Set(phrase.match(/(?<!\})\b[a-z]{4,}\b/g));
    const left = (i) => table.get(phrase)[i].match(/[A-Za-z]+/g)?.some((w) => words.has(w));
    return !sameWord.has(phrase) && left(sv) && left(ru);
  });
  const unused = Object.keys(own).filter((phrase) => !table.has(phrase));
  if (missing.length || half.length || unused.length)
    throw new Error(
      [
        ...missing.map((p) => `Not in the web app's translations nor in own-phrases.json: ${p}`),
        ...half.map((p) => `Only partly translated; give it in own-phrases.json: ${p}`),
        ...unused.map((p) => `In own-phrases.json but not in phrases.txt: ${p}`),
      ].join("\n"),
    );
  files.set(
    "android/mbl-ui-locales.json",
    `${JSON.stringify({ locales, phrases: Object.fromEntries(table) })}\n`,
  );
  return files;
}

/** Files of earlier runs that no longer belong, such as a removed icon's. */
function leftovers(files) {
  const folders = new Set([...files.keys()].map((file) => path.dirname(file)));
  return [...folders]
    .filter((folder) => folder !== "android" && fs.existsSync(path.join(DESIGN, folder)))
    .flatMap((folder) => fs.readdirSync(path.join(DESIGN, folder)).map((f) => `${folder}/${f}`))
    .filter((file) => !files.has(file));
}

async function main() {
  const check = process.argv.includes("--check");
  const files = await outputs();
  const old = leftovers(files);
  const changed = [...files].filter(([file, text]) => {
    const full = path.join(DESIGN, file);
    return !fs.existsSync(full) || fs.readFileSync(full, "utf8") !== text;
  });
  if (check) {
    const wrong = [...changed.map(([file]) => file), ...old];
    if (wrong.length) {
      console.error(
        `design/ is out of date; run node web/scripts/design-export.mjs:\n  ${wrong.join("\n  ")}`,
      );
      process.exit(1);
    }
    console.log(`design/ is up to date (${files.size} files)`);
    return;
  }
  for (const [file, text] of changed) {
    fs.mkdirSync(path.dirname(path.join(DESIGN, file)), { recursive: true });
    fs.writeFileSync(path.join(DESIGN, file), text);
  }
  for (const file of old) fs.unlinkSync(path.join(DESIGN, file));
  console.log(`${changed.length} written, ${old.length} removed, ${files.size} in all`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url))
  await main();
