# Provenance: libreoffice-interop.docx

External-writer DOCX interop fixture for batch572. This file was **not**
produced by wordcraft-engine; it was written by LibreOffice Writer's DOCX
export filter so the acceptance test exercises a foreign writer's package
(styles, theme, settings, section properties) rather than our own output.

- Writer: LibreOffice 24.2.7.2 420(Build:2), Linux x86_64
  (`docProps/app.xml` inside the fixture records
  `Application = LibreOffice/24.2.7.2$Linux_X86_64 LibreOffice_project/420$Build-2`).
- Produced: 2026-12-23 (coordinator, Wordcraft batch572).
- Command: `soffice --headless --norestore --convert-to docx:"MS Word 2007 XML" source.html`
- SHA-256: `d14b8bd45db8020e0aa5c8d884160f716d5efcc9f8d94ea0e5423009e588b718`
- Size: 5666 bytes.

Source `source.html` (exact):

```html
<!DOCTYPE html>
<html><head><meta charset="utf-8"><title>Wordcraft Interop Fixture</title></head>
<body>
<h1>Interop Heading</h1>
<p>Plain start <b>bold middle</b> plain end.</p>
<p>Second paragraph stays plain.</p>
</body></html>
```

Resulting `word/document.xml` structure: paragraph 1 `pStyle=Heading1`
("Interop Heading"), paragraph 2 `pStyle=BodyText` with runs
"Plain start " / bold "bold middle" / " plain end.", paragraph 3
`pStyle=BodyText` ("Second paragraph stays plain."), plus a `sectPr`.

Do not regenerate or re-save this fixture with wordcraft-engine or another
tool: the acceptance test asserts the original bytes are unchanged, and any
regeneration must update the SHA-256 above and this provenance note.
