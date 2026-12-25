// Builds the Whisper native extension (SPEC §18.6).
//   node scripts/build-native-whisper.mjs lib [--target <rust triple>] --out <dir>
//       builds the library for this machine (or a target) and copies it to <dir>/lib/<platform>/
//       macOS builds both architectures and joins them with `lipo` (the manifest's macos-universal); with --host-only it
//       builds only this machine's architecture (for trying it locally; not a universal binary).
//   node scripts/build-native-whisper.mjs assemble --libs <dir> [--out dist] [--vad <file>]
//       stages package/ + the libraries found under <dir>/lib + the Silero VAD model (downloaded with a pinned sha256 unless --vad
//       is given) and zips it to <out>/native.whisper-<version>.alext
// The Android build needs ANDROID_NDK_HOME (or the Android SDK's ndk folder).

import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const ext = join(root, "extensions", "native-whisper");
const VAD = {
  file: "ggml-silero-v5.1.2.bin",
  url: "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v5.1.2.bin",
  sha256: "29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf",
  size: 885098,
};

const [mode, ...rest] = process.argv.slice(2);
const opt = (name, def) => {
  const i = rest.indexOf(`--${name}`);
  return i >= 0 ? rest[i + 1] : def;
};

function run(cmd, args, options = {}) {
  const r = spawnSync(cmd, args, { stdio: "inherit", ...options });
  if (r.status !== 0) {
    console.error(`${cmd} ${args.join(" ")} failed`);
    process.exit(r.status ?? 1);
  }
}

const sha256 = (file) => createHash("sha256").update(readFileSync(file)).digest("hex");

function cargoBuild(target) {
  const args = ["build", "--release"];
  if (target) args.push("--target", target);
  const env = { ...process.env };
  if (target?.includes("android")) {
    const ndk = process.env.ANDROID_NDK_HOME ?? process.env.ANDROID_NDK ?? findNdk();
    if (!ndk) throw new Error("set ANDROID_NDK_HOME");
    const host = process.platform === "darwin" ? "darwin-x86_64" : process.platform === "win32" ? "windows-x86_64" : "linux-x86_64";
    const bin = join(ndk, "toolchains", "llvm", "prebuilt", host, "bin");
    const api = "24";
    env.ANDROID_NDK_HOME = ndk;
    env.ANDROID_NDK = ndk;
    env.CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = join(bin, `aarch64-linux-android${api}-clang`);
    env.CC_aarch64_linux_android = join(bin, `aarch64-linux-android${api}-clang`);
    env.CXX_aarch64_linux_android = join(bin, `aarch64-linux-android${api}-clang++`);
    env.AR_aarch64_linux_android = join(bin, "llvm-ar");
    env.CMAKE_ANDROID_ARCH_ABI = "arm64-v8a";
    // bindgen needs the NDK's headers for the target.
    env.BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android = `--sysroot=${join(bin, "..", "sysroot")} --target=aarch64-linux-android${api}`;
    env.ANDROID_PLATFORM = `android-${api}`;
  }
  if (target?.includes("android") && process.platform === "darwin") {
    // whisper-rs-sys decides to link `ggml-blas` from the build machine's OS, which is wrong when cross-compiling from a Mac: an empty
    // archive on rustc's search path satisfies it (there is no BLAS backend on Android).
    const stubs = join(root, "target", "native-whisper", "stubs");
    mkdirSync(stubs, { recursive: true });
    writeFileSync(join(stubs, "libggml-blas.a"), "!<arch>\n");
    // CARGO_ENCODED_RUSTFLAGS (not RUSTFLAGS): the repository path may contain spaces.
    env.CARGO_ENCODED_RUSTFLAGS = ["-L", `native=${stubs}`].join("\x1f");
  }
  if (target?.includes("windows") || process.platform === "win32") env.RUSTFLAGS = `${env.RUSTFLAGS ?? ""} -C target-feature=+crt-static`;
  run("cargo", args, { cwd: ext, env });
  const dir = join(root, "target", "native-whisper", ...(target ? [target] : []), "release");
  return dir;
}

function findNdk() {
  const sdk = process.env.ANDROID_HOME ?? process.env.ANDROID_SDK_ROOT ?? join(process.env.HOME ?? "", "Library", "Android", "sdk");
  const base = join(sdk, "ndk");
  return existsSync(base) ? join(base, readdirSync(base).sort().at(-1)) : null;
}

function copyLib(from, out, platformDir, name) {
  const dest = join(out, "lib", platformDir);
  mkdirSync(dest, { recursive: true });
  copyFileSync(from, join(dest, name));
  // macOS refuses to load an unsigned library ("no cdhash"); ad-hoc is enough with the app's disable-library-validation entitlement.
  if (process.platform === "darwin" && name.endsWith(".dylib")) run("codesign", ["--force", "-s", "-", join(dest, name)]);
  console.log(`[whisper] ${join(dest, name)}`);
}

if (mode === "lib") {
  const out = resolve(opt("out", join(root, "dist", "whisper-libs")));
  const target = opt("target");
  const platform = target ?? `${process.platform}`;
  if (target?.includes("android")) {
    copyLib(join(cargoBuild(target), "libwhisper_ext.so"), out, "android-arm64", "libwhisper_ext.so");
  } else if (platform === "darwin" && rest.includes("--host-only")) {
    copyLib(join(cargoBuild(undefined), "libwhisper_ext.dylib"), out, "macos", "libwhisper_ext.dylib");
  } else if (platform === "darwin" || target?.includes("apple")) {
    const a = cargoBuild("aarch64-apple-darwin");
    const x = cargoBuild("x86_64-apple-darwin");
    const dest = join(out, "lib", "macos");
    mkdirSync(dest, { recursive: true });
    run("lipo", ["-create", join(a, "libwhisper_ext.dylib"), join(x, "libwhisper_ext.dylib"), "-output", join(dest, "libwhisper_ext.dylib")]);
    run("codesign", ["--force", "-s", "-", join(dest, "libwhisper_ext.dylib")]);
    console.log(`[whisper] ${join(dest, "libwhisper_ext.dylib")} (universal)`);
  } else if (platform === "win32" || target?.includes("windows")) {
    copyLib(join(cargoBuild(target), "whisper_ext.dll"), out, "windows", "whisper_ext.dll");
  } else {
    copyLib(join(cargoBuild(target), "libwhisper_ext.so"), out, "linux", "libwhisper_ext.so");
  }
} else if (mode === "assemble") {
  const libs = resolve(opt("libs", join(root, "dist", "whisper-libs")));
  const outDir = resolve(opt("out", join(root, "dist")));
  const manifest = JSON.parse(readFileSync(join(ext, "package", "extension.json"), "utf8"));
  const stage = join(outDir, "stage-native-whisper");
  rmSync(stage, { recursive: true, force: true });
  cpSync(join(ext, "package"), stage, { recursive: true });
  copyFileSync(join(root, "sdk", "panel.js"), join(stage, "panel.js")); // the Whisper screen uses it (build-extensions.mjs does this for bundled ones)
  if (!existsSync(join(libs, "lib"))) throw new Error(`no libraries under ${libs}/lib`);
  cpSync(join(libs, "lib"), join(stage, "lib"), { recursive: true });
  // Only the libraries the manifest lists may be missing (a partial build); at least one must be there.
  const present = Object.entries(manifest.runtime.libraries).filter(([, p]) => existsSync(join(stage, p)));
  if (!present.length) throw new Error("none of the libraries in extension.json were built");
  const missing = Object.entries(manifest.runtime.libraries).filter(([, p]) => !existsSync(join(stage, p)));
  if (missing.length) {
    console.warn(`[whisper] not built, dropped from the manifest: ${missing.map(([k]) => k).join(", ")}`);
    manifest.runtime.libraries = Object.fromEntries(present);
    manifest.platforms = manifest.platforms.filter((p) => present.some(([k]) => k.startsWith(p)));
    writeFileSync(join(stage, "extension.json"), JSON.stringify(manifest, null, 2) + "\n");
  }
  mkdirSync(join(stage, "models"), { recursive: true });
  const vadSrc = opt("vad");
  const vadDest = join(stage, "models", VAD.file);
  if (vadSrc) copyFileSync(vadSrc, vadDest);
  else {
    const r = spawnSync("curl", ["-fsSL", "-o", vadDest, VAD.url], { stdio: "inherit" });
    if (r.status !== 0) throw new Error("could not download the VAD model");
  }
  if (statSync(vadDest).size !== VAD.size || sha256(vadDest) !== VAD.sha256) throw new Error("the VAD model does not match its pinned sha256");
  writeFileSync(join(stage, "NOTICE.md"), [
    "Whisper extension notices",
    "",
    "- whisper.cpp (MIT, Georgi Gerganov and contributors) is compiled into the library.",
    "- whisper-rs (Unlicense) provides the Rust bindings.",
    "- OpenAI Whisper model weights (MIT) are downloaded on demand from huggingface.co/ggerganov/whisper.cpp.",
    "- The Silero voice activity model (MIT, Silero Team) is shipped as models/" + VAD.file + ".",
    "",
  ].join("\n"));
  mkdirSync(outDir, { recursive: true });
  const alext = join(outDir, `${manifest.id}-${manifest.version}.alext`);
  rmSync(alext, { force: true });
  // extension.json must be at the root of the zip.
  if (process.platform === "win32") run("powershell", ["-NoProfile", "-Command", `Compress-Archive -Path '${stage}\\*' -DestinationPath '${alext}.zip'; Move-Item '${alext}.zip' '${alext}'`]);
  else run("zip", ["-qr", alext, "."], { cwd: stage });
  console.log(`[whisper] ${alext}  ${statSync(alext).size} bytes  sha256 ${sha256(alext)}`);
} else {
  console.error("usage: build-native-whisper.mjs lib|assemble ...");
  process.exit(2);
}
