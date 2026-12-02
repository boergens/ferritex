#!/usr/bin/env python3
"""Generate the glyph-name -> Unicode table pdfTeX uses for ToUnicode (glyphtounicode.tex),
restricted to the glyphs of the Computer Modern / AMS fonts math typesetting draws."""
import re, subprocess, sys

def kpse(name):
    return subprocess.check_output(['kpsewhich', name], text=True).strip()

FONTS = ['cmr10', 'cmr7', 'cmr5', 'cmbx10', 'cmti10', 'cmss10', 'cmtt10', 'cmmi10', 'cmmi7',
         'cmsy10', 'cmsy7', 'cmex10', 'cmex7', 'msam10', 'msbm10', 'eufm10', 'rsfs10',
         'cmmib10', 'cmbsy10']
names = set()
for f in FONTS:
    try:
        path = kpse(f + '.pfb')
    except subprocess.CalledProcessError:
        continue
    if not path:
        continue
    data = open(path, 'rb').read()
    # cleartext part: before 'eexec'
    head = data[:data.find(b'eexec')].decode('latin-1')
    for m in re.finditer(r'dup\s+(\d+)\s*/([A-Za-z0-9._]+)\s+put', head):
        names.add(m.group(2))

g2u = {}
per_font = {}
FAMILIES = ('cmmi', 'cmmib', 'cmsy', 'cmbsy', 'msam')
for line in open(kpse('glyphtounicode.tex'), encoding='latin-1'):
    m = re.match(r'\\pdfglyphtounicode\{([^}]*)\}\{([0-9A-Fa-f ]+)\}', line.strip())
    if m:
        key = m.group(1)
        if key.startswith('tfm:'):
            font, glyph = key[4:].split('/', 1)
            if re.sub(r'[0-9]+$', '', font) in FAMILIES:
                per_font[(font, glyph)] = m.group(2).split()
        else:
            g2u[key] = m.group(2).split()


def utf(cps):
    units = b''.join(int(cp, 16).to_bytes(2, 'big') for cp in cps)
    return ''.join('\\u{%X}' % ord(ch) for ch in units.decode('utf-16-be'))

out = ['//! Glyph names of the Computer Modern and AMS math fonts and the Unicode text pdfTeX gives',
       '//! them in ToUnicode maps (TeX Live\'s glyphtounicode.tex, which pdflatex loads). Generated',
       '//! by `tools/gen_glyph_unicode.py`; names absent here get no ToUnicode entry, as in pdfTeX.',
       '',
       '/// Sorted by name.',
       'pub(crate) static GLYPH_TO_UNICODE: &[(&str, &str)] = &[']
count = 0
for n in sorted(names, key=lambda s: s.encode()):
    if n in g2u:
        text = utf(g2u[n])
        out.append(f'    ("{n}", "{text}"),')
        count += 1
out.append('];')
out.append('')
out.append('/// Font-specific entries (`tfm:<font>/<glyph>`), which take precedence; sorted.')
out.append('pub(crate) static FONT_GLYPH_TO_UNICODE: &[(&str, &str, &str)] = &[')
for (font, glyph) in sorted(per_font, key=lambda k: (k[0].encode(), k[1].encode())):
    out.append(f'    ("{font}", "{glyph}", "{utf(per_font[(font, glyph)])}"),')
out.append('];')
out.append('')
out.append('''/// The Unicode text pdfTeX gives glyph `name` of TFM font `font`, if any.
pub(crate) fn glyph_unicode(font: &str, name: &str) -> Option<&'static str> {
    if let Ok(i) = FONT_GLYPH_TO_UNICODE.binary_search_by(|(f, g, _)| {
        (f.as_bytes(), g.as_bytes()).cmp(&(font.as_bytes(), name.as_bytes()))
    }) {
        return Some(FONT_GLYPH_TO_UNICODE[i].2);
    }
    GLYPH_TO_UNICODE
        .binary_search_by(|(k, _)| k.as_bytes().cmp(name.as_bytes()))
        .ok()
        .map(|i| GLYPH_TO_UNICODE[i].1)
}
''')
sys.stdout.write('\n'.join(out))
print(f'{len(names)} names, {count} mapped', file=sys.stderr)
