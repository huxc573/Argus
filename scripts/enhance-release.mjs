// Create and push an `enhance-<version>-main-Dev<N>` tag for the fork's
// unsigned enhance release. The matching tag triggers
// .github/workflows/enhance-release.yml to build and publish the installer.
//
//   node scripts/enhance-release.mjs [--dry-run]
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const dryRun = process.argv.slice(2).includes("--dry-run");
const git = (...args) => execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();

if (git("rev-parse", "--abbrev-ref", "HEAD") !== "enhance") {
  throw new Error("enhance 发布只能在 enhance 分支上创建标签");
}
if (git("status", "--porcelain") !== "") {
  throw new Error("工作区不干净；请先提交或处理改动再创建 enhance 发布标签");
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
if (git("tag", "--list", tag)) {
  throw new Error(`标签已存在：${tag}`);
}
if (dryRun) {
  console.log(`dry-run: ${tag}`);
  process.exit(0);
}

git("tag", "-a", tag, "-m", `Argus ${version}+main-Dev${next}`);
kept.push(`enhance\t${next}`);
writeFileSync(counterFile, `${kept.join("\n")}\n`);
git("push", "origin", tag);
console.log(`已创建并推送标签 ${tag}；等待 GitHub Actions 构建并发布安装包。`);
