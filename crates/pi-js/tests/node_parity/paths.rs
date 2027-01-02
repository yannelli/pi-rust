use serde_json::json;

const SCRIPT: &str = r##"
const path = require('node:path');
const { posix, win32 } = path;
const fs = require('node:fs');
const cwd = path.join(__dirname, 'glob-case');
fs.mkdirSync(path.join(cwd, 'src', 'lib'), { recursive: true });
for (const file of ['src/index.js', 'src/lib/util.js', 'src/.hidden']) {
  fs.writeFileSync(path.join(cwd, file), '');
}
const glob = (pattern, exclude) => fs.globSync(pattern, { cwd, exclude }).map(p => p.split(path.sep).join('/')).sort();
return {
  driveBasenameSuffix: [win32.basename('C:/src/a.js', 'C:/src/a.js'), win32.basename('C:a.js', 'a.js')],
  unicodeRelative: [win32.relative('C:/\u0130/old', 'C:/\u0130/New'), win32.relative('C:/\u0130', 'C:/\u0130/child')],
  deviceRoots: [win32.normalize('//./PhysicalDrive0'), win32.resolve('//?/C:/dir', '..'),
    win32.normalize('//./COM1:'), win32.normalize('//host/share'), win32.join('\\\\.\\CON:', 'q')],
  resolvedNamespace: [win32.toNamespacedPath('//?/C:/src/../file'), win32.toNamespacedPath('//./pipe/./service')],
  paddedBraceRanges: [posix.matchesGlob('v03', 'v{05..01..2}'), posix.matchesGlob('v3', 'v{01..05}'),
    win32.matchesGlob('v-01', 'v{-02..02}'), win32.matchesGlob('v001', 'v{-02..02}')],
  globSeparators: [posix.matchesGlob('src///a.js', 'src/*.js'), win32.matchesGlob('src\\a.js', 'src//*.js'),
    posix.matchesGlob('//host/share', '/host/share'), win32.matchesGlob('//host/share', '/host/share')],
  terminalGlobstarFiles: [glob('src/**'), glob('src/**', ['src/lib/**'])],
  directoryOnlyGlobs: [glob('src/'), glob('src/*/'), glob('src/**/'), glob('src/index.js/')],
};
"##;

#[tokio::test]
async fn path_flavors_and_glob_traversal() {
    super::check(
        SCRIPT,
        json!({
            "driveBasenameSuffix": ["", "a.js"],
            "unicodeRelative": ["..\\New", "child"],
            "deviceRoots": ["\\\\.\\PhysicalDrive0", "\\\\?\\C:", "\\\\?\\COM1:\\", "\\\\host\\share\\", "\\\\.\\CON:\\q"],
            "resolvedNamespace": ["\\\\?\\C:\\file", "\\\\.\\pipe\\service"],
            "paddedBraceRanges": [true, false, true, true],
            "globSeparators": [true, true, true, false],
            "terminalGlobstarFiles": [["src", "src/index.js", "src/lib", "src/lib/util.js"], ["src", "src/index.js"]],
            "directoryOnlyGlobs": [["src"], ["src/lib"], ["src", "src/lib"], []],
        }),
    )
    .await;
}
