"""Explicit CLT qualification must not hide an ordinary Xcode/license failure."""
from pathlib import Path
import os
import subprocess

SCRIPT = Path(__file__).resolve().parents[3] / 'rust/stata_backend/qualify_macos.sh'


def run_identity(tmp_path, *, developer='', compiler=None, xcode_status=0):
    compiler = compiler or '/Library/Developer/CommandLineTools/usr/bin/clang'
    xcrun = tmp_path / 'xcrun'
    xcrun.write_text('#!/bin/bash\ncase "$1" in\n'
                      f'--find) echo "{compiler}";;\n'
                      '--show-sdk-path) echo /test/sdk;;\n'
                      '--show-sdk-version) echo 26.2;;\nesac\n')
    xcode = tmp_path / 'xcodebuild'
    xcode.write_text(f'#!/bin/bash\necho called > "{tmp_path}/xcode-called"\n'
                     f'echo Xcode-test\nexit {xcode_status}\n')
    xcrun.chmod(0o755)
    xcode.chmod(0o755)
    function = SCRIPT.read_text().split('apple_toolchain_identity() {', 1)[1].split('\n}\n', 1)[0]
    shell = 'set -euo pipefail\nfail() { echo "$*" >&2; exit 1; }\napple_toolchain_identity() {' + function + '\n}\n'
    shell += 'apple_toolchain_identity\nprintf "%s\\n" "$apple_toolchain_kind" "$xcode_version" "$apple_sdk_version"\n'
    environment = dict(os.environ, PATH=f'{tmp_path}:/usr/bin:/bin', DEVELOPER_DIR=developer)
    return subprocess.run(['/bin/bash', '-c', shell], text=True, capture_output=True, env=environment)


def test_explicit_clt_does_not_invoke_xcode(tmp_path):
    result = run_identity(tmp_path, developer='/Library/Developer/CommandLineTools', xcode_status=69)
    assert result.returncode == 0, result.stderr
    assert result.stdout.splitlines() == ['COMMAND_LINE_TOOLS', 'NOT_USED_COMMAND_LINE_TOOLS', '26.2']
    assert not (tmp_path / 'xcode-called').exists()


def test_default_xcode_failure_stays_a_failure(tmp_path):
    result = run_identity(tmp_path, xcode_status=69)
    assert result.returncode != 0
    assert (tmp_path / 'xcode-called').exists()
    assert 'COMMAND_LINE_TOOLS' not in result.stdout


def test_clt_must_resolve_its_own_compiler(tmp_path):
    result = run_identity(tmp_path, developer='/Library/Developer/CommandLineTools', compiler='/test/other/clang')
    assert result.returncode != 0
    assert 'different compiler' in result.stderr


def test_ordinary_xcode_identity_is_preserved(tmp_path):
    result = run_identity(tmp_path)
    assert result.returncode == 0
    assert result.stdout.splitlines() == ['XCODE', 'Xcode-test', '26.2']


# The loader of macOS 27 refuses a plugin whose symbol string table (LC_SYMTAB
# stroff) is not at a multiple of 8, which the release profile's
# strip = "symbols" produces. The qualifier builds with Cargo's strip off,
# strips with Apple's strip before signing, and checks every slice. The checks
# below run the script's own functions against a stand-in for otool.
SYMTAB = ('Load command 6\n     cmd LC_SYMTAB\n cmdsize 24\n  symoff 5554848\n'
          '   nsyms 251\n  stroff {offset}\n strsize 8144\n')
LISTING = ('plugin:\nLoad command 5\n            cmd LC_DYLD_INFO_ONLY\n        cmdsize 48\n'
           '     export_off 5541160\n    export_size 3432\n{symtab}'
           'Load command 7\n            cmd LC_DYSYMTAB\n        cmdsize 80\n      ilocalsym 0\n')


def run_alignment(tmp_path, listing):
    (tmp_path / 'listing.txt').write_text(listing)
    otool = tmp_path / 'otool'
    otool.write_text(f'#!/bin/bash\ncat "{tmp_path}/listing.txt"\n')
    otool.chmod(0o755)
    script = SCRIPT.read_text()
    functions = script[script.index('string_table_offset() {'):script.index('\nverify_slice() {')]
    shell = 'set -euo pipefail\nfail() { echo "$*" >&2; exit 1; }\n' + functions
    shell += '\nverify_string_table_alignment plugin arm64\necho ACCEPTED\n'
    environment = dict(os.environ, PATH=f'{tmp_path}:/usr/bin:/bin')
    return subprocess.run(['/bin/bash', '-c', shell], text=True, capture_output=True, env=environment)


def test_aligned_string_table_is_accepted(tmp_path):
    result = run_alignment(tmp_path, LISTING.format(symtab=SYMTAB.format(offset=5559600)))
    assert result.returncode == 0, result.stderr
    assert result.stdout.strip() == 'ACCEPTED'


def test_misaligned_string_table_is_refused(tmp_path):
    # 4229188 is the offset in the arm64 plugin of 0.6.0: 4 modulo 8.
    result = run_alignment(tmp_path, LISTING.format(symtab=SYMTAB.format(offset=4229188)))
    assert result.returncode != 0
    assert 'offset 4229188, not a multiple of 8' in result.stderr
    assert 'ACCEPTED' not in result.stdout


def test_file_without_symbol_table_is_refused(tmp_path):
    result = run_alignment(tmp_path, LISTING.format(symtab=''))
    assert result.returncode != 0
    assert 'no LC_SYMTAB string-table offset' in result.stderr
    assert 'ACCEPTED' not in result.stdout


def test_build_strips_with_apple_strip_before_signing_and_checks_every_slice():
    script = SCRIPT.read_text()
    build = script[script.index('build_target() {'):]
    build = build[:build.index('\n}\n')]
    assert 'CARGO_PROFILE_RELEASE_STRIP=none \\\n' in build
    assert 'apple_strip=/usr/bin/strip\n' in script
    for architecture in ('arm64', 'x86_64'):
        strip = f'"${{apple_strip}}" -x "${{{architecture}_candidate}}"'
        sign = f'codesign --force --sign - --timestamp=none "${{{architecture}_candidate}}"'
        assert script.count(strip) == 1
        assert script.index(strip) < script.index(sign)
    verify = script[script.index('\nverify_slice() {'):]
    verify = verify[:verify.index('\n}\n')]
    assert 'verify_string_table_alignment "${artifact}" "${architecture}"' in verify
    for candidate, architecture in (('arm64_candidate', 'arm64'), ('x86_64_candidate', 'x86_64'),
                                    ('universal_candidate', 'arm64'), ('universal_candidate', 'x86_64')):
        assert f'verify_slice "${{{candidate}}}" {architecture} ' in script
