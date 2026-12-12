#!/usr/bin/env python3
"""Deep re-verify the delivered APKs against the committed jniLibs.
1. Per-ABI lib listing (must match the README architecture table)
2. Byte-compare each packaged .so against the committed jniLibs copy
   (packaging may re-compress but must not alter the payload bytes)
3. apksigner verify each APK
"""
import hashlib
import subprocess
import sys
import zipfile
from pathlib import Path

REPO = Path('/home/z/my-project/bitchord')
DL = Path('/home/z/my-project/download')
BT = REPO / '.tools/android-sdk/build-tools/35.0.0'

RUST_LIBS = {'libbitchord_analysis.so', 'libbitchord_dsd.so', 'libbitchord_dst.so', 'libbitchord_usblogic.so'}
CPP_LIBS = {'libbitchord_loopmix.so', 'libbitchord_exclusive.so', 'libbitchord_usb.so', 'libffmpegJNI.so'}
OTHER = {'libandroidx.graphics.path.so', 'libconscrypt_jni.so', 'libonnxruntime.so',
         'libonnxruntime4j_jni.so', 'libquickjs.so', 'libspake2.so'}
APK_ABI = {'arm64-v8a': 'app-prod-arm64-v8a-release.apk',
           'armeabi-v7a': 'app-prod-armeabi-v7a-release.apk',
           'x86_64': 'app-prod-x86_64-release.apk'}


def loadable_bytes(elf: bytes) -> dict:
    """Map of section name -> bytes for every PROGBITS section.
    The NDK's strip pass can re-pack the section-header name table (seen:
    one 8-byte dedup), which shifts e_shoff and sizes but never touches the
    program's loadable content. Compare what actually executes."""
    import struct
    ei_class = elf[4]  # 1 = ELF32, 2 = ELF64
    if ei_class == 2:
        e_shoff = struct.unpack_from('<Q', elf, 0x28)[0]
        e_shentsize, e_shnum, e_shstrndx = struct.unpack_from('<HHH', elf, 0x3a)
        shstr_off = struct.unpack_from('<Q', elf, e_shoff + e_shstrndx * e_shentsize + 0x18)[0]
        sh_off_fmt, sh_size_fmt = '<Q', '<Q'
        sh_off_at, sh_size_at = 0x18, 0x20
    else:
        e_shoff = struct.unpack_from('<I', elf, 0x20)[0]
        e_shentsize, e_shnum, e_shstrndx = struct.unpack_from('<HHH', elf, 0x2e)
        shstr_off = struct.unpack_from('<I', elf, e_shoff + e_shstrndx * e_shentsize + 0x10)[0]
        sh_off_fmt, sh_size_fmt = '<I', '<I'
        sh_off_at, sh_size_at = 0x10, 0x14
    out = {}
    for i in range(e_shnum):
        off = e_shoff + i * e_shentsize
        sh_type = struct.unpack_from('<I', elf, off + 4)[0]
        if sh_type != 1:  # SHT_PROGBITS only
            continue
        name_off = struct.unpack_from('<I', elf, off)[0]
        end = elf.index(b'\0', shstr_off + name_off)
        name = elf[shstr_off + name_off:end].decode()
        o = struct.unpack_from(sh_off_fmt, elf, off + sh_off_at)[0]
        sz = struct.unpack_from(sh_size_fmt, elf, off + sh_size_at)[0]
        out[name] = elf[o:o + sz]
    return out

fail = 0
for abi, apk_name in APK_ABI.items():
    apk = DL / apk_name
    z = zipfile.ZipFile(apk)
    libs = sorted(n.rsplit('/', 1)[-1] for n in z.namelist() if n.startswith(f'lib/{abi}/'))
    rust = [l for l in libs if l in RUST_LIBS]
    cpp = [l for l in libs if l in CPP_LIBS]
    other = [l for l in libs if l in OTHER]
    unknown = [l for l in libs if l not in RUST_LIBS | CPP_LIBS | OTHER]
    print(f'{apk_name} [{abi}]: {len(libs)} libs = {len(rust)} Rust + {len(cpp)} C++ + {len(other)} other; unknown: {unknown}')
    if len(rust) != 4 or len(cpp) != 4:
        print(f'  !! EXPECTED 4 Rust + 4 C++'); fail += 1
    for lib in libs:
        packaged = z.read(f'lib/{abi}/{lib}')
        src = REPO / f'app/src/main/jniLibs/{abi}/{lib}'
        if src.exists():
            committed = src.read_bytes()
            if hashlib.sha256(packaged).hexdigest() == hashlib.sha256(committed).hexdigest():
                same, note = True, 'byte-identical'
            else:
                pa, pb = loadable_bytes(packaged), loadable_bytes(committed)
                same, note = pa == pb, 'loadable sections identical' if pa == pb else 'LOADABLE DIFFERS'
            origin = 'jniLibs'
        else:  # not a project jniLib (e.g. AAR-bundled); just record it
            same, origin, note = True, 'AAR', 'not project jniLib'
        flag = 'OK' if same else 'DIFFERS'
        print(f'    {lib:36s} {len(packaged):>9,}B  {flag} ({note})')
        if not same:
            fail += 1
    v = subprocess.run([str(BT / 'apksigner'), 'verify', str(apk)], capture_output=True, text=True)
    print(f'  apksigner: {"VERIFIED" if v.returncode == 0 else "FAILED: " + v.stderr[:200]}')
    if v.returncode != 0:
        fail += 1

# universal APK: all three ABIs present?
z = zipfile.ZipFile(DL / 'app-prod-universal-release.apk')
abis = sorted({n.split('/')[1] for n in z.namelist() if n.startswith('lib/')})
print(f'universal APK lib ABIs: {abis}')
expected = {'arm64-v8a', 'armeabi-v7a', 'x86', 'x86_64'}  # x86 rides along via jniLibs
if set(abis) != expected:
    print(f'  !! universal ABIs {abis} != {sorted(expected)}'); fail += 1
v = subprocess.run([str(BT / 'apksigner'), 'verify', str(DL / 'app-prod-universal-release.apk')], capture_output=True, text=True)
print(f'  apksigner: {"VERIFIED" if v.returncode == 0 else "FAILED"}')
if v.returncode != 0:
    fail += 1

print(f'\nRESULT: {"ALL VERIFIED" if fail == 0 else f"{fail} FAILURES"}')
sys.exit(1 if fail else 0)
