// Build the local unsigned enhance installer, create its `enhance-<version>-main-Dev<N>`
// tag, and publish a GitHub Release on the fork without GitHub Actions.
//
//   node scripts/enhance-release.mjs [--dry-run]
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const dryRun = process.argv.slice(2).includes("--dry-run");
const git = (...args) => {
  const result = spawnSync("git", args, { cwd: root, encoding: "utf8" });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`git ${args.join(" ")} 失败：${result.stderr || result.stdout}`);
  return (result.stdout ?? "").trim();
};

if (git("rev-parse", "--abbrev-ref", "HEAD") !== "enhance") {
  throw new Error("enhance 发布只能在 enhance 分支上执行");
}
if (git("status", "--porcelain") !== "") {
  throw new Error("工作区不干净；请先提交或处理改动再发布 enhance");
}

const version = JSON.parse(readFileSync(join(root, "package.json"), "utf8")).version;
const common = resolve(root, git("rev-parse", "--git-common-dir"));
const counterFile = join(common, "argus-dev-builds.txt");
const text = existsSync(counterFile) ? readFileSync(counterFile, "utf8") : "";
let next = 1;
const kept = [];
for (const line of text.split("\n")) {
  if (!line) continue;
  const [name, value] = line.split("\t");
  if (name === "enhance") {
    next = Number.parseInt(value ?? "0", 10) + 1;
  } else {
    kept.push(line);
  }
}
const tag = `enhance-${version}-main-Dev${next}`;
if (git("tag", "--list", tag)) throw new Error(`标签已存在：${tag}`);
if (dryRun) {
  console.log(`dry-run: ${tag}`);
  process.exit(0);
}

const env = { ...process.env, ARGUS_DEV_BUILD: "1", ARGUS_DEV_NUMBER: String(next) };
const build = spawnSync(process.execPath, ["scripts/build.mjs", "--installer", "--dev", "--arch", "x64"], {
  cwd: root,
  stdio: "inherit",
  env,
});
if (build.error) throw build.error;
if (build.status !== 0) throw new Error(`安装包构建失败（${build.status}）`);

const name = `Argus_${version}+main-Dev${next}_x64-setup.exe`;
const installer = join(root, "target/release/bundle/nsis", name);
if (!existsSync(installer)) throw new Error(`未找到安装包：${installer}`);
const dist = join(root, "dist/enhance");
mkdirSync(dist, { recursive: true });
copyFileSync(installer, join(dist, name));
const hash = createHash("sha256").update(readFileSync(installer)).digest("hex");
const noteStart = readFileSync(join(root, "changelog/zh-CN.md"), "utf8").indexOf("## 未发布");
let body = "";
if (noteStart >= 0) {
  const rest = readFileSync(join(root, "changelog/zh-CN.md"), "utf8").slice(noteStart);
  const nextHeading = rest.indexOf("\n## ", 1);
  body = (nextHeading >= 0 ? rest.slice(0, nextHeading) : rest).replace(/^## 未发布\s*/, "").trim();
}
const notes = `自用 enhance 分支安装包（未签名，手动下载安装）。\n\n${body}\n`;
const staged = join(root, "target/release/bundle");
const notesFile = join(staged, "enhance-release-notes.md");
const sumsFile = join(staged, "SHA256SUMS.txt");
writeFileSync(notesFile, notes);
writeFileSync(sumsFile, `${hash}  ${name}\n`);

git("tag", "-a", tag, "-m", `Argus ${version}+main-Dev${next}`);
kept.push(`enhance\t${next}`);
writeFileSync(counterFile, `${kept.join("\n")}\n`);
git("push", "origin", tag);
const release = spawnSync(
  "gh",
  [
    "release",
    "create",
    tag,
    join(dist, name),
    sumsFile,
    "--repo",
    "huxc573/Argus",
    "--title",
    `Argus ${version}+main-Dev${next}`,
    "--notes-file",
    notesFile,
  ],
  { cwd: root, stdio: "inherit", env },
);
if (release.error) throw release.error;
if (release.status !== 0) throw new Error(`GitHub Release 发布失败（${release.status}），标签已推送：${tag}`);
console.log(`已发布：https://github.com/huxc573/Argus/releases/tag/${tag}`);
