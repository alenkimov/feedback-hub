import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const failures = [];

function fail(code, detail) {
  failures.push(`[${code}] ${detail}`);
}

function walk(dir, exts) {
  const out = [];
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      out.push(...walk(full, exts));
    } else if (exts.some((ext) => entry.name.endsWith(ext))) {
      out.push(full);
    }
  }
  return out;
}

// 1. VG-03 / VER-01..VER-02: Single VERSION CalVer (YYYY.M.N without leading month zero) sync
const versionPath = path.join(ROOT, "VERSION");
if (!fs.existsSync(versionPath)) {
  fail("VER-02", "Missing root VERSION file");
} else {
  const ver = fs.readFileSync(versionPath, "utf8").trim();
  const calverRx = /^(\d{4})\.([1-9]\d?)\.(\d+)$/;
  const match = ver.match(calverRx);
  if (!match || Number(match[2]) > 12) {
    fail(
      "VER-01",
      `Invalid CalVer '${ver}' in VERSION (expected YYYY.M.N without leading month zero)`,
    );
  } else {
    const pkg = JSON.parse(
      fs.readFileSync(path.join(ROOT, "package.json"), "utf8"),
    );
    if (pkg.version !== ver) {
      fail("VER-02", `package.json version '${pkg.version}' != VERSION '${ver}'`);
    }
    const tauriConf = JSON.parse(
      fs.readFileSync(path.join(ROOT, "src-tauri", "tauri.conf.json"), "utf8"),
    );
    if (tauriConf.version !== ver) {
      fail(
        "VER-02",
        `src-tauri/tauri.conf.json version '${tauriConf.version}' != VERSION '${ver}'`,
      );
    }
    const cargoRaw = fs.readFileSync(
      path.join(ROOT, "src-tauri", "Cargo.toml"),
      "utf8",
    );
    const cargoMatch = cargoRaw.match(/^version\s*=\s*"([^"]+)"/m);
    if (!cargoMatch || cargoMatch[1] !== ver) {
      fail(
        "VER-02",
        `src-tauri/Cargo.toml version '${cargoMatch?.[1] ?? "missing"}' != VERSION '${ver}'`,
      );
    }
  }
}

// 2. PORT-04: Verify feedback-hub uses registered dev port 1422
const viteRaw = fs.readFileSync(path.join(ROOT, "vite.config.ts"), "utf8");
if (!viteRaw.includes("port: 1422")) {
  fail("PORT-04", "vite.config.ts must bind registered dev port 1422");
}
const tauriRaw = fs.readFileSync(
  path.join(ROOT, "src-tauri", "tauri.conf.json"),
  "utf8",
);
if (!tauriRaw.includes("http://localhost:1422")) {
  fail(
    "PORT-04",
    "src-tauri/tauri.conf.json devUrl must be http://localhost:1422",
  );
}

// 3. VG-04 / DS-22: AI-slop blacklist, NT-05, DS-16, strict typing
const uiRules = [
  {
    code: "DS-22.2",
    rx: /\banimate-(?:ping|pulse)\b/,
    msg: "Banned pulsing/pinging status animation",
  },
  {
    code: "DS-22.1",
    rx: /\b(?:purple|violet|fuchsia|indigo)-\d{2,3}\b/,
    msg: "Banned default AI purple/violet/indigo utility",
  },
  {
    code: "DS-22.5",
    rx: /\btransition-all\b|transition\s*:\s*all\b/,
    msg: "Banned transition-all / transition: all",
  },
  {
    code: "DS-16",
    rx: /\bMONOGRAM\b/,
    msg: "Banned MONOGRAM stub map (use bundled real brand icons)",
  },
  {
    code: "NT-05",
    rx: /\bfixed\b[^"'\n]*\bbottom-\d+[^"'\n]*\bright-\d+/,
    msg: "Banned desktop bottom-right floating toast",
  },
  {
    code: "DS-09",
    rx: /HTTP 500|Internal Server Error/,
    msg: "Banned raw HTTP 500 / Internal Server Error copy in UI",
  },
  {
    code: "VG-02",
    rx: /\bas any\b|@ts-ignore/,
    msg: "Banned 'as any' or '@ts-ignore'",
  },
];

for (const file of walk(path.join(ROOT, "src"), [".ts", ".tsx", ".css"])) {
  const rel = path.relative(ROOT, file).replace(/\\/g, "/");
  const content = fs.readFileSync(file, "utf8");
  const lines = content.split(/\r?\n/);

  if (lines.length > 800) {
    fail("VG-02", `${rel} has ${lines.length} lines (limit <= 800)`);
  }

  for (const rule of uiRules) {
    lines.forEach((line, idx) => {
      if (rule.rx.test(line)) {
        fail(rule.code, `${rel}:${idx + 1} — ${rule.msg}`);
      }
    });
  }
}

// 4. VG-02: Rust module line limit (<= 800)
for (const file of walk(path.join(ROOT, "src-tauri", "src"), [".rs"])) {
  const rel = path.relative(ROOT, file).replace(/\\/g, "/");
  const lines = fs.readFileSync(file, "utf8").split(/\r?\n/);
  if (lines.length > 800) {
    fail("VG-02", `${rel} has ${lines.length} lines (limit <= 800)`);
  }
}

if (failures.length > 0) {
  console.error("UI / Standards Gate FAILED:");
  for (const item of failures) {
    console.error(`  - ${item}`);
  }
  process.exit(1);
}

console.log("check-ui-standards: PASS (VERSION sync, port 1422, DS-22 blacklist, <= 800 SLOC)");
