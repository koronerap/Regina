"""Phosphor simge sabitlerini üretir.

Kaynak: crates/regina-app/assets/icons/phosphor-codepoints.txt (her satır: AD KODNOKTASI).
Çıktı:  crates/regina-app/src/icons/phosphor.rs

Kod noktası listesini yenilemek için (yeni Phosphor sürümü):
    python scripts/gen-icons.py --from-rs <egui-phosphor>/src/variants/codepoints.rs
"""

import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TXT = os.path.join(ROOT, "crates", "regina-app", "assets", "icons", "phosphor-codepoints.txt")
OUT = os.path.join(ROOT, "crates", "regina-app", "src", "icons", "phosphor.rs")


def read_rs(path):
    pat = re.compile(r'pub const ([A-Z0-9_]+): &str = "\\u\{([0-9A-Fa-f]+)\}"')
    with open(path, encoding="utf-8") as f:
        return [(m.group(1), m.group(2).upper()) for m in pat.finditer(f.read())]


def read_txt(path):
    out = []
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line and not line.startswith("#"):
                name, cp = line.split()
                out.append((name, cp.upper()))
    return out


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "--from-rs":
        entries = read_rs(sys.argv[2])
        with open(TXT, "w", encoding="utf-8", newline="\n") as f:
            f.write("# Phosphor Icons kod noktaları (MIT, https://github.com/phosphor-icons)\n")
            for name, cp in entries:
                f.write(f"{name} {cp}\n")
    entries = read_txt(TXT)
    if not entries:
        sys.exit("kod noktası bulunamadı")
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        f.write("// Bu dosya scripts/gen-icons.py ile üretilir; elle düzenlemeyin.\n")
        f.write("// Phosphor Icons (MIT) — https://github.com/phosphor-icons\n\n")
        for name, cp in entries:
            f.write(f'pub const {name}: &str = "\\u{{{cp}}}";\n')
    print(f"{len(entries)} simge -> {os.path.relpath(OUT, ROOT)}")


if __name__ == "__main__":
    main()
