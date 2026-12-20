#!/usr/bin/env node
/**
 * The transcriber DCC's Linux engine carries, so an agent on a machine can
 * understand an attached audio: `whisper/` with whisper.cpp's CLI (pinned
 * release, checksum checked) built twice, for the processors of the last ten
 * years and for the ones before, and `scripts/machine-audio/transcribe`, which
 * picks. Each is one file with nothing to load beside it: whisper.cpp's own
 * pick at run time needs libraries that each bring their C++ runtime, and
 * those crash together. The converter and the model are downloaded by the
 * machine (crates/dcc-server/src/machine_audio.rs).
 *
 *   node scripts/build-machine-audio.mjs [x86_64|aarch64]
 *
 * Zig is the compiler: it targets glibc 2.35 whatever the runner has, knows
 * every ARM extension, and builds the same files on a Mac. Needs `zig` and
 * `cmake`; writes target/machine-audio/<arch>/whisper.
 */
import { chmodSync, copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { availableParallelism } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';

const version = '1.9.6';
const sourceSha256 = '7ab15dc88022d2425ad94dcffd8abbf1b6d7018089b4e48d6b40780738e0b445';
const glibc = '2.35';

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), '..');
const arch = process.argv[2] ?? (process.arch === 'arm64' ? 'aarch64' : 'x86_64');
if (!['x86_64', 'aarch64'].includes(arch)) {
  throw new Error(`no transcriber for ${arch}`);
}
const cache = join(repoRoot, 'target', 'machine-audio');
const work = join(cache, arch);
const out = join(work, 'whisper');

function run(command, args) {
  const result = spawnSync(command, args, { stdio: 'inherit' });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}

function source() {
  const archive = join(cache, `whisper.cpp-${version}.tar.gz`);
  mkdirSync(cache, { recursive: true });
  if (!existsSync(archive)) {
    run('curl', ['-fsSL', `https://github.com/ggml-org/whisper.cpp/archive/refs/tags/v${version}.tar.gz`, '-o', archive]);
  }
  const actual = createHash('sha256').update(readFileSync(archive)).digest('hex');
  if (actual !== sourceSha256) {
    rmSync(archive, { force: true });
    throw new Error(`whisper.cpp checksum mismatch: expected ${sourceSha256}, got ${actual}`);
  }
  run('tar', ['-xzf', archive, '-C', cache]);
  return join(cache, `whisper.cpp-${version}`);
}

/**
 * GCC names an ARM processor by architecture (`-march=armv8.2-a+dotprod+fp16`),
 * Zig by its features (`-mcpu=generic+v8_2a+dotprod+fullfp16`).
 */
const march = `for arg do
  shift
  case "$arg" in
    -march=armv8-a*) arg="-mcpu=generic\${arg#-march=armv8-a}" ;;
    -march=armv*)
      name=\${arg#-march=armv}; version=\${name%%-a*}; features=\${name#*-a}
      arg="-mcpu=generic+v$(echo "$version" | tr . _)a$(echo "$features" | sed 's/+fp16/+fullfp16/')" ;;
  esac
  set -- "$@" "$arg"
done
`;

/** cmake takes a program, not "zig cc -target ...": one small script each. */
function tool(name, command) {
  const path = join(work, 'zig', name);
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, `#!/bin/sh\n${march}exec zig ${command} "$@"\n`);
  chmodSync(path, 0o755);
  return path;
}

const target = `${arch}-linux-gnu.${glibc}`;
const x86 = (state) => ['GGML_AVX', 'GGML_AVX2', 'GGML_FMA', 'GGML_F16C', 'GGML_BMI2'].map((name) => `-D${name}=${state}`);
// The names `transcribe` looks for.
const builds = arch === 'x86_64'
  ? { 'whisper-cli': ['-DGGML_SSE42=ON', ...x86('ON')], 'whisper-cli-old': ['-DGGML_SSE42=ON', ...x86('OFF')] }
  : {
      'whisper-cli': ['-DGGML_CPU_ARM_ARCH=armv8.2-a+dotprod+fp16'],
      'whisper-cli-old': ['-DGGML_CPU_ARM_ARCH=armv8-a'],
    };
const sourceDir = source();
rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
for (const [name, options] of Object.entries(builds)) {
  const build = join(work, 'build', name);
  rmSync(build, { recursive: true, force: true });
  run('cmake', [
    '-S', sourceDir,
    '-B', build,
    '-DCMAKE_SYSTEM_NAME=Linux',
    `-DCMAKE_SYSTEM_PROCESSOR=${arch}`,
    `-DCMAKE_C_COMPILER=${tool('cc', `cc -target ${target}`)}`,
    `-DCMAKE_CXX_COMPILER=${tool('cxx', `c++ -target ${target}`)}`,
    `-DCMAKE_AR=${tool('ar', 'ar')}`,
    `-DCMAKE_RANLIB=${tool('ranlib', 'ranlib')}`,
    '-DCMAKE_BUILD_TYPE=Release',
    '-DCMAKE_EXE_LINKER_FLAGS=-s',
    '-DBUILD_SHARED_LIBS=OFF',
    '-DGGML_NATIVE=OFF',
    '-DGGML_OPENMP=OFF',
    '-DGGML_CCACHE=OFF',
    '-DWHISPER_BUILD_TESTS=OFF',
    '-DWHISPER_BUILD_SERVER=OFF',
    ...options,
  ]);
  run('cmake', ['--build', build, '--target', 'whisper-cli', '-j', String(availableParallelism())]);
  // Built without them it still works, several times slower: say so here.
  const flags = readFileSync(join(build, 'ggml/src/CMakeFiles/ggml-cpu.dir/flags.make'), 'utf8');
  const fast = arch === 'x86_64' ? flags.includes('-mavx2') : flags.includes('+dotprod');
  if (fast !== (name === 'whisper-cli')) {
    throw new Error(`${name} came out with the wrong processor options`);
  }
  copyFileSync(join(build, 'bin', 'whisper-cli'), join(out, name));
  chmodSync(join(out, name), 0o755);
}
copyFileSync(join(repoRoot, 'scripts', 'machine-audio', 'transcribe'), join(out, 'transcribe'));
chmodSync(join(out, 'transcribe'), 0o755);
console.log(`[build-machine-audio] whisper.cpp ${version} for ${target} in ${out}`);
