#!/usr/bin/env node
/**
 * R-047 / CS-01 Production SLOC & Deep-Module Ratchet Checker (Rust + TypeScript/TSX/JS).
 *
 * Counts Production SLOC excluding blanks, comments, generated schemas, inline Rust
 * `#[cfg(test)]` blocks, and verified pure `// strict: static-catalog` files.
 */
import fs from "node:fs";
import path from "node:path";

const DEFAULT_WARN_FILE = 800;
const DEFAULT_MAX_FILE = 1200;
const DEFAULT_MAX_FN = 150;
const STATIC_CATALOG_MAX_RAW = 2500;

const EXCLUDE_DIRS = new Set([
  ".git",
  "node_modules",
  "target",
  "dist",
  "build",
  "data",
  "migrations",
  "scratch",
]);
const GENERATED_SUFFIXES = [".d.ts", ".gen.ts", ".min.js", ".min.mjs"];
const SUPPORTED_EXTS = new Set([".rs", ".ts", ".tsx", ".js", ".jsx", ".mjs"]);
const SHALLOW_NAME_RE = /(?:_helpers|_recent|_part\d+)\.[a-z]+$/i;
const STATIC_CATALOG_RE = /^\s*\/\/\s*strict:\s*static-catalog\b/;
const TS_REGEX_PREV = new Set([
  "(", ",", "=", ":", "[", "!", "&", "|", "?", "{", ";",
  "return", "throw", "case", "typeof", "void", "in", "of",
]);

function isIdentChar(ch, allowDollar) {
  const c = ch.charCodeAt(0);
  return (
    (c >= 65 && c <= 90) ||
    (c >= 97 && c <= 122) ||
    (c >= 48 && c <= 57) ||
    ch === "_" ||
    (allowDollar && ch === "$")
  );
}

function skipQuoted(src, start, quote, line) {
  let i = start;
  const n = src.length;
  while (i < n) {
    const ch = src[i];
    if (ch === "\\") {
      if (i + 1 < n && src[i + 1] === "\n") line += 1;
      i += 2;
      continue;
    }
    if (ch === "\n") line += 1;
    else if (ch === quote) return [i + 1, line];
    i += 1;
  }
  return [n, line];
}

function matchBraceSpan(tokens, openIdx) {
  let depth = 0;
  for (let i = openIdx; i < tokens.length; i += 1) {
    const t = tokens[i];
    if (t.kind === "punct") {
      if (t.text === "{") depth += 1;
      else if (t.text === "}") {
        depth -= 1;
        if (depth === 0) return i;
      }
    }
  }
  return tokens.length - 1;
}

function tokenizeRust(src) {
  const tokens = [];
  let i = 0;
  const n = src.length;
  let line = 1;
  while (i < n) {
    const ch = src[i];
    if (ch === "\n") {
      line += 1;
      i += 1;
      continue;
    }
    if (/\s/.test(ch)) {
      i += 1;
      continue;
    }
    if (ch === "/" && src[i + 1] === "/") {
      const nl = src.indexOf("\n", i + 2);
      i = nl === -1 ? n : nl;
      continue;
    }
    if (ch === "/" && src[i + 1] === "*") {
      let depth = 1;
      i += 2;
      while (i < n && depth > 0) {
        if (src[i] === "\n") {
          line += 1;
          i += 1;
        } else if (src[i] === "/" && src[i + 1] === "*") {
          depth += 1;
          i += 2;
        } else if (src[i] === "*" && src[i + 1] === "/") {
          depth -= 1;
          i += 2;
        } else {
          i += 1;
        }
      }
      continue;
    }
    if ((ch === "r" || (ch === "b" && src[i + 1] === "r")) && i + 1 < n) {
      let j = i + (ch === "b" ? 2 : 1);
      let hashes = 0;
      while (j < n && src[j] === "#") {
        hashes += 1;
        j += 1;
      }
      if (src[j] === '"') {
        const startLine = line;
        j += 1;
        const closing = '"' + "#".repeat(hashes);
        const end = src.indexOf(closing, j);
        const endIdx = end === -1 ? n : end + closing.length;
        for (let k = j; k < endIdx; k += 1) {
          if (src[k] === "\n") line += 1;
        }
        tokens.push({ kind: "lit", text: '""', line: startLine });
        i = endIdx;
        continue;
      }
    }
    if (ch === '"' || (ch === "b" && src[i + 1] === '"')) {
      const startLine = line;
      [i, line] = skipQuoted(src, i + (ch === "b" ? 2 : 1), '"', line);
      tokens.push({ kind: "lit", text: '""', line: startLine });
      continue;
    }
    if (ch === "'" && i + 1 < n) {
      if (src[i + 1] === "\\") {
        const endQ = src.indexOf("'", i + 2);
        if (endQ !== -1 && endQ - i <= 12) {
          tokens.push({ kind: "lit", text: "''", line });
          i = endQ + 1;
          continue;
        }
      } else if (src[i + 2] === "'") {
        tokens.push({ kind: "lit", text: "''", line });
        i += 3;
        continue;
      }
    }
    if (isIdentChar(ch, false) && !/[0-9]/.test(ch)) {
      let j = i + 1;
      while (j < n && isIdentChar(src[j], false)) j += 1;
      tokens.push({ kind: "ident", text: src.slice(i, j), line });
      i = j;
      continue;
    }
    tokens.push({ kind: "punct", text: ch, line });
    i += 1;
  }
  return tokens;
}

function rustCfgTestRanges(tokens) {
  const ranges = [];
  let i = 0;
  const n = tokens.length;
  while (i < n) {
    if (tokens[i].kind === "punct" && tokens[i].text === "#" && tokens[i + 1]?.text === "[") {
      const attrStart = i;
      let j = i + 2;
      let depth = 1;
      const idents = [];
      while (j < n && depth > 0) {
        if (tokens[j].kind === "punct") {
          if (tokens[j].text === "[") depth += 1;
          else if (tokens[j].text === "]") depth -= 1;
        } else if (tokens[j].kind === "ident") {
          idents.push(tokens[j].text);
        }
        j += 1;
      }
      if (idents.includes("cfg") && idents.includes("test") && !idents.includes("not")) {
        let k = j;
        let matched = false;
        while (k < n) {
          if (tokens[k].kind === "punct" && tokens[k].text === "{") {
            const endIdx = matchBraceSpan(tokens, k);
            ranges.push([attrStart, endIdx]);
            i = endIdx + 1;
            matched = true;
            break;
          }
          if (tokens[k].kind === "punct" && tokens[k].text === ";") {
            ranges.push([attrStart, k]);
            i = k + 1;
            matched = true;
            break;
          }
          k += 1;
        }
        if (!matched) i = j;
        continue;
      }
    }
    i += 1;
  }
  return ranges;
}

function analyzeRust(relPath, src) {
  const rawLines = src.split(/\r?\n/);
  const marked = rawLines.slice(0, 20).some((l) => STATIC_CATALOG_RE.test(l));
  const tokens = tokenizeRust(src);
  const excluded = new Set();
  for (const [s, e] of rustCfgTestRanges(tokens)) {
    for (let k = s; k <= e; k += 1) excluded.add(k);
  }
  const prodTokens = tokens.filter((_, idx) => !excluded.has(idx));
  const prodLines = new Set(prodTokens.map((t) => t.line));

  if (marked) {
    if (rawLines.length > STATIC_CATALOG_MAX_RAW) {
      return {
        relPath,
        prodSloc: prodLines.size,
        catalogError: `static-catalog exceeds ${STATIC_CATALOG_MAX_RAW} raw lines (${rawLines.length})`,
        functions: [],
      };
    }
    const forbidden = new Set(["if", "match", "for", "while", "loop"]);
    for (let idx = 0; idx < prodTokens.length; idx += 1) {
      const t = prodTokens[idx];
      if (t.kind === "ident" && forbidden.has(t.text)) {
        return { relPath, prodSloc: prodLines.size, catalogError: `static-catalog contains \`${t.text}\``, functions: [] };
      }
      if (t.kind === "ident" && t.text === "fn" && prodTokens[idx - 1]?.text !== "const") {
        return { relPath, prodSloc: prodLines.size, catalogError: "static-catalog contains non-const `fn`", functions: [] };
      }
    }
    return { relPath, prodSloc: 0, catalogError: null, functions: [] };
  }

  const functions = [];
  let i = 0;
  while (i < prodTokens.length) {
    const t = prodTokens[i];
    if (t.kind === "ident" && t.text === "fn" && prodTokens[i + 1]?.kind === "ident") {
      const fnName = prodTokens[i + 1].text;
      let j = i + 2;
      let paren = 0;
      while (j < prodTokens.length) {
        const cur = prodTokens[j];
        if (cur.kind === "punct") {
          if (cur.text === "(") paren += 1;
          else if (cur.text === ")") paren = Math.max(0, paren - 1);
          else if (cur.text === ";" && paren === 0) {
            j = -1;
            break;
          } else if (cur.text === "{" && paren === 0) break;
        }
        j += 1;
      }
      if (j !== -1 && prodTokens[j]?.text === "{") {
        const endIdx = matchBraceSpan(prodTokens, j);
        let sloc = 0;
        for (let ln = t.line; ln <= prodTokens[endIdx].line; ln += 1) {
          if (prodLines.has(ln)) sloc += 1;
        }
        functions.push({ name: fnName, line: t.line, sloc });
        i = endIdx + 1;
        continue;
      }
    }
    i += 1;
  }
  return { relPath, prodSloc: prodLines.size, catalogError: null, functions };
}

function skipTsTemplate(src, start, line) {
  let i = start + 1;
  const n = src.length;
  while (i < n) {
    const ch = src[i];
    if (ch === "\\") {
      if (src[i + 1] === "\n") line += 1;
      i += 2;
      continue;
    }
    if (ch === "\n") {
      line += 1;
      i += 1;
      continue;
    }
    if (ch === "`") return [i + 1, line];
    if (ch === "$" && src[i + 1] === "{") {
      i += 2;
      let depth = 1;
      while (i < n && depth > 0) {
        const c = src[i];
        if (c === "\n") {
          line += 1;
          i += 1;
        } else if (c === "{") {
          depth += 1;
          i += 1;
        } else if (c === "}") {
          depth -= 1;
          i += 1;
        } else if (c === "`") {
          [i, line] = skipTsTemplate(src, i, line);
        } else if (c === "'" || c === '"') {
          [i, line] = skipQuoted(src, i + 1, c, line);
        } else {
          i += 1;
        }
      }
      continue;
    }
    i += 1;
  }
  return [n, line];
}

function trySkipTsRegex(src, start) {
  const n = src.length;
  if (src[start + 1] === ">") return null;
  let j = start + 1;
  let inClass = false;
  while (j < n && src[j] !== "\n") {
    const c = src[j];
    if (c === "\\") {
      j += 2;
      continue;
    }
    if (c === "[") inClass = true;
    else if (c === "]") inClass = false;
    else if (c === "/" && !inClass) {
      j += 1;
      while (j < n && /[a-zA-Z]/.test(src[j])) j += 1;
      return j;
    }
    j += 1;
  }
  return null;
}

function tokenizeTs(src) {
  const tokens = [];
  let i = 0;
  const n = src.length;
  let line = 1;
  while (i < n) {
    const ch = src[i];
    if (ch === "\n") {
      line += 1;
      i += 1;
      continue;
    }
    if (/\s/.test(ch)) {
      i += 1;
      continue;
    }
    if (ch === "/" && src[i + 1] === "/") {
      const nl = src.indexOf("\n", i + 2);
      i = nl === -1 ? n : nl;
      continue;
    }
    if (ch === "/" && src[i + 1] === "*") {
      i += 2;
      while (i < n) {
        if (src[i] === "\n") {
          line += 1;
          i += 1;
        } else if (src[i] === "*" && src[i + 1] === "/") {
          i += 2;
          break;
        } else {
          i += 1;
        }
      }
      continue;
    }
    if (ch === "/" && (tokens.length === 0 || TS_REGEX_PREV.has(tokens[tokens.length - 1].text))) {
      const endRe = trySkipTsRegex(src, i);
      if (endRe !== null) {
        tokens.push({ kind: "lit", text: "//", line });
        i = endRe;
        continue;
      }
    }
    if (ch === "`") {
      const startLine = line;
      [i, line] = skipTsTemplate(src, i, line);
      tokens.push({ kind: "lit", text: "``", line: startLine });
      continue;
    }
    if (ch === "'" || ch === '"') {
      const startLine = line;
      [i, line] = skipQuoted(src, i + 1, ch, line);
      tokens.push({ kind: "lit", text: ch + ch, line: startLine });
      continue;
    }
    if (ch === "=" && src[i + 1] === ">") {
      tokens.push({ kind: "punct", text: "=>", line });
      i += 2;
      continue;
    }
    if (isIdentChar(ch, true) && !/[0-9]/.test(ch)) {
      let j = i + 1;
      while (j < n && isIdentChar(src[j], true)) j += 1;
      tokens.push({ kind: "ident", text: src.slice(i, j), line });
      i = j;
      continue;
    }
    tokens.push({ kind: "punct", text: ch, line });
    i += 1;
  }
  return tokens;
}

function analyzeTs(relPath, src) {
  const rawLines = src.split(/\r?\n/);
  const marked = rawLines.slice(0, 20).some((l) => STATIC_CATALOG_RE.test(l));
  const tokens = tokenizeTs(src);
  const prodLines = new Set(tokens.map((t) => t.line));

  if (marked) {
    if (rawLines.length > STATIC_CATALOG_MAX_RAW) {
      return {
        relPath,
        prodSloc: prodLines.size,
        catalogError: `static-catalog exceeds ${STATIC_CATALOG_MAX_RAW} raw lines (${rawLines.length})`,
        functions: [],
      };
    }
    const forbidden = new Set(["function", "if", "for", "while", "switch", "try"]);
    for (const t of tokens) {
      if ((t.kind === "ident" && forbidden.has(t.text)) || (t.kind === "punct" && t.text === "=>")) {
        return { relPath, prodSloc: prodLines.size, catalogError: `static-catalog contains \`${t.text}\``, functions: [] };
      }
    }
    return { relPath, prodSloc: 0, catalogError: null, functions: [] };
  }

  const functions = [];
  let depth = 0;
  let i = 0;
  while (i < tokens.length) {
    const t = tokens[i];
    if (t.kind === "punct") {
      if (t.text === "{") depth += 1;
      else if (t.text === "}") depth = Math.max(0, depth - 1);
      i += 1;
      continue;
    }
    if (depth === 0 && t.kind === "ident" && t.text === "function" && tokens[i + 1]?.kind === "ident") {
      const fnName = tokens[i + 1].text;
      let j = i + 2;
      let paren = 0;
      while (j < tokens.length) {
        const cur = tokens[j];
        if (cur.kind === "punct") {
          if (cur.text === "(") paren += 1;
          else if (cur.text === ")") paren = Math.max(0, paren - 1);
          else if (cur.text === ";" && paren === 0) {
            j = -1;
            break;
          } else if (cur.text === "{" && paren === 0) break;
        }
        j += 1;
      }
      if (j !== -1 && tokens[j]?.text === "{") {
        const endIdx = matchBraceSpan(tokens, j);
        let sloc = 0;
        for (let ln = t.line; ln <= tokens[endIdx].line; ln += 1) {
          if (prodLines.has(ln)) sloc += 1;
        }
        functions.push({ name: fnName, line: t.line, sloc });
        i = endIdx + 1;
        continue;
      }
    }
    if (depth === 0 && t.kind === "ident" && (t.text === "const" || t.text === "let") && tokens[i + 1]?.kind === "ident") {
      const varName = tokens[i + 1].text;
      let j = i + 2;
      let paren = 0;
      let arrowIdx = -1;
      while (j < tokens.length) {
        const cur = tokens[j];
        if (cur.kind === "punct") {
          if (cur.text === "(") paren += 1;
          else if (cur.text === ")") paren = Math.max(0, paren - 1);
          else if (cur.text === "=>" && paren === 0) {
            arrowIdx = j;
            break;
          } else if ((cur.text === ";" || cur.text === "{") && paren === 0) break;
        }
        j += 1;
      }
      if (arrowIdx !== -1 && tokens[arrowIdx + 1]?.text === "{") {
        const endIdx = matchBraceSpan(tokens, arrowIdx + 1);
        let sloc = 0;
        for (let ln = t.line; ln <= tokens[endIdx].line; ln += 1) {
          if (prodLines.has(ln)) sloc += 1;
        }
        functions.push({ name: varName, line: t.line, sloc });
        i = endIdx + 1;
        continue;
      }
    }
    i += 1;
  }
  return { relPath, prodSloc: prodLines.size, catalogError: null, functions };
}

function walkFiles(root, includes) {
  const out = [];
  const bases = includes.length ? includes.map((inc) => path.join(root, inc)) : [root];
  for (const base of bases) {
    if (!fs.existsSync(base)) continue;
    const stack = [base];
    while (stack.length) {
      const cur = stack.pop();
      for (const entry of fs.readdirSync(cur, { withFileTypes: true })) {
        const full = path.join(cur, entry.name);
        if (entry.isDirectory()) {
          if (!EXCLUDE_DIRS.has(entry.name)) stack.push(full);
        } else if (entry.isFile()) {
          const ext = path.extname(entry.name).toLowerCase();
          if (!SUPPORTED_EXTS.has(ext)) continue;
          if (GENERATED_SUFFIXES.some((s) => entry.name.endsWith(s))) continue;
          out.push(full);
        }
      }
    }
  }
  return out.sort();
}

function parseArgs(argv) {
  const opts = {
    root: process.cwd(),
    includes: [],
    baseline: "",
    writeBaseline: false,
    lower: false,
    quietWarnings: false,
    warnFile: DEFAULT_WARN_FILE,
    maxFile: DEFAULT_MAX_FILE,
    maxFn: DEFAULT_MAX_FN,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i];
    if (a === "--root") opts.root = path.resolve(argv[++i]);
    else if (a === "--include") opts.includes.push(argv[++i]);
    else if (a === "--baseline") opts.baseline = argv[++i];
    else if (a === "--write-baseline") opts.writeBaseline = true;
    else if (a === "--lower") opts.lower = true;
    else if (a === "--quiet-warnings") opts.quietWarnings = true;
    else if (a === "--warn-file") opts.warnFile = Number(argv[++i]);
    else if (a === "--max-file") opts.maxFile = Number(argv[++i]);
    else if (a === "--max-fn") opts.maxFn = Number(argv[++i]);
  }
  return opts;
}

function main() {
  const opts = parseArgs(process.argv.slice(2));
  const baselinePath = opts.baseline
    ? path.isAbsolute(opts.baseline)
      ? opts.baseline
      : path.join(opts.root, opts.baseline)
    : "";
  const baseline = baselinePath && fs.existsSync(baselinePath)
    ? JSON.parse(fs.readFileSync(baselinePath, "utf8"))
    : null;
  const baseFiles = baseline?.files_over_max ?? {};
  const baseFns = baseline?.functions_over_max ?? {};

  const files = walkFiles(opts.root, opts.includes);
  const failures = [];
  const warnings = [];
  const curFiles = {};
  const curFns = {};

  for (const full of files) {
    const rel = path.relative(opts.root, full).replace(/\\/g, "/");
    const src = fs.readFileSync(full, "utf8");
    const rep = full.endsWith(".rs") ? analyzeRust(rel, src) : analyzeTs(rel, src);
    if (rep.catalogError) {
      failures.push(`[CS-01] ${rel}: ${rep.catalogError}`);
      continue;
    }
    if (SHALLOW_NAME_RE.test(rel)) {
      warnings.push(`[CS-01 WARN] ${rel}: shallow filename pattern (*_helpers/_recent/_partN)`);
    }
    if (rep.prodSloc > opts.maxFile) {
      curFiles[rel] = rep.prodSloc;
      const pinned = baseFiles[rel];
      if (pinned == null) {
        failures.push(`[CS-01] ${rel}: ${rep.prodSloc} prod SLOC > ${opts.maxFile} hard limit`);
      } else if (rep.prodSloc > pinned) {
        failures.push(`[CS-01] ${rel}: ${rep.prodSloc} prod SLOC grew past baseline ${pinned}`);
      }
    } else if (rep.prodSloc > opts.warnFile) {
      warnings.push(`[CS-01 WARN] ${rel}: ${rep.prodSloc} prod SLOC (> ${opts.warnFile} soft target)`);
    }
    for (const fn of rep.functions) {
      if (fn.sloc > opts.maxFn) {
        const key = `${rel}::${fn.name}`;
        curFns[key] = Math.max(curFns[key] ?? 0, fn.sloc);
        const pinnedFn = baseFns[key];
        if (pinnedFn == null) {
          failures.push(`[CS-01] ${rel}:${fn.line} ${fn.name}(): ${fn.sloc} prod SLOC > ${opts.maxFn} fn limit`);
        } else if (fn.sloc > pinnedFn) {
          failures.push(`[CS-01] ${rel}:${fn.line} ${fn.name}(): ${fn.sloc} prod SLOC grew past baseline ${pinnedFn}`);
        }
      }
    }
  }

  const sortObj = (obj) => Object.fromEntries(Object.keys(obj).sort().map((k) => [k, obj[k]]));

  if (opts.writeBaseline) {
    const payload = {
      limits: { warn_file: opts.warnFile, max_file: opts.maxFile, max_fn: opts.maxFn },
      files_over_max: sortObj(curFiles),
      functions_over_max: sortObj(curFns),
    };
    fs.writeFileSync(baselinePath, `${JSON.stringify(payload, null, 2)}\n`, "utf8");
    console.log(`check-sloc: wrote baseline (${Object.keys(curFiles).length} files >${opts.maxFile}, ${Object.keys(curFns).length} fns >${opts.maxFn})`);
    process.exit(0);
  }

  if (opts.lower) {
    const nextFiles = {};
    for (const [k, v] of Object.entries(curFiles)) {
      if (k in baseFiles) nextFiles[k] = Math.min(v, baseFiles[k]);
    }
    const nextFns = {};
    for (const [k, v] of Object.entries(curFns)) {
      if (k in baseFns) nextFns[k] = Math.min(v, baseFns[k]);
    }
    const payload = {
      limits: { warn_file: opts.warnFile, max_file: opts.maxFile, max_fn: opts.maxFn },
      files_over_max: sortObj(nextFiles),
      functions_over_max: sortObj(nextFns),
    };
    fs.writeFileSync(baselinePath, `${JSON.stringify(payload, null, 2)}\n`, "utf8");
    console.log(`check-sloc: lowered baseline -> ${path.relative(opts.root, baselinePath)}`);
    process.exit(failures.length ? 1 : 0);
  }

  if (!opts.quietWarnings) {
    for (const w of warnings) console.log(w);
  }
  if (failures.length) {
    console.error(`check-sloc: FAILED (${failures.length} violation(s) across ${files.length} files):`);
    for (const f of failures) console.error(`  - ${f}`);
    process.exit(1);
  }
  console.log(
    `check-sloc: PASS (${files.length} files scanned, ${Object.keys(curFiles).length} baselined >${opts.maxFile}, ${Object.keys(curFns).length} baselined fns >${opts.maxFn}, ${warnings.length} warnings)`,
  );
}

main();
