import { spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, lstatSync, mkdirSync, unlinkSync } from 'node:fs'
import { join, resolve, parse } from 'node:path'

const env = { ...process.env }
// --release builds the signed, non-debuggable APK for publishing (signing setup: README).
const release = process.argv.includes('--release')
const mode = release ? 'release' : 'debug'
const Mode = release ? 'Release' : 'Debug'
const [arch, abi, flavor] = process.argv.includes('--emulator')
  ? ['x86_64', 'x86_64', 'X86_64']
  : ['aarch64', 'arm64-v8a', 'Arm64']
if (process.platform === 'win32' && env.LOCALAPPDATA) {
  const android = join(env.LOCALAPPDATA, 'Android')
  for (const [key, folder] of [['ANDROID_HOME', 'Sdk'], ['NDK_HOME', 'lf-ndk'], ['JAVA_HOME', 'jdk17']]) {
    const dir = join(android, folder)
    if (!env[key] && existsSync(dir)) env[key] = dir
  }
  // Kotlin's incremental cache cannot relativize paths on different drives.
  if (parse(env.CARGO_HOME || env.LOCALAPPDATA).root !== parse(process.cwd()).root) {
    env['ORG_GRADLE_PROJECT_kotlin.incremental'] = 'false'
  }
}

const build = spawnSync(process.execPath, [
  'node_modules/@tauri-apps/cli/tauri.js', 'android', 'build', '--apk', ...(release ? [] : ['--debug']), '--target', arch,
], { env, encoding: 'utf8', stdio: ['inherit', 'inherit', 'pipe'], maxBuffer: 32 * 1024 * 1024 })
if (build.error) throw build.error
if (!build.status && !build.signal) {
  process.stderr.write(build.stderr)
  process.exit(0)
}

// Tauri has compiled the complete native library, including the bundled Vue assets.
// Only Windows' denied symlink step can safely be replaced by a copy.
const name = 'liblogseq_first_lib.so'
if (process.platform !== 'win32' || !build.stderr.includes('Creation symbolic link is not allowed')
    || !build.stderr.includes(name) || !build.stderr.includes(abi)) {
  process.stderr.write(build.stderr)
  process.exit(build.status || 1)
}
console.log('Windows 未启用符号链接，复制', abi, '原生库并使用 Gradle 打包。')
const cwd = resolve('src-tauri/gen/android')
const dest = join(cwd, 'app/src/main/jniLibs', abi)
const target = join(dest, name)
const source = resolve(env.CARGO_TARGET_DIR || 'src-tauri/target', arch + '-linux-android/' + mode, name)
mkdirSync(dest, { recursive: true })
if (lstatSync(target, { throwIfNoEntry: false })?.isSymbolicLink()) unlinkSync(target)
copyFileSync(source, target)
// Keep full debug info in target/, remove it only from the packaged copy.
const strip = join(env.NDK_HOME || '', 'toolchains/llvm/prebuilt/windows-x86_64/bin/llvm-strip.exe')
if (existsSync(strip)) {
  const stripped = spawnSync(strip, ['--strip-debug', target], { stdio: 'inherit' })
  if (stripped.status !== 0) throw Error('原生库调试信息处理失败')
}
const result = spawnSync('cmd.exe', ['/d', '/c', '.\\gradlew.bat', ':app:assemble' + flavor + Mode,
  '-x', ':app:rustBuild' + flavor + Mode, '--no-configuration-cache'], { cwd, env, stdio: 'inherit' })
if (result.error) throw result.error
if (result.status !== 0) process.exit(result.status || 1)
const dir = flavor.toLowerCase()
console.log(join(cwd, 'app/build/outputs/apk', dir, mode, 'app-' + dir + '-' + mode + '.apk'))
