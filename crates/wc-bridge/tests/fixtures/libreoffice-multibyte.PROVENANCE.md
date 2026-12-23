# Provenance: libreoffice-multibyte.docx

External-writer DOCX interop fixture for batch574. This file was **not**
produced by wordcraft-engine; it was written by LibreOffice Writer's DOCX
export filter to exercise UTF-8 byte offsets at bold run boundaries on
external open and after a Wordcraft save-as/reopen.

- Writer: LibreOffice 24.2.7.2 420(Build:2), Linux x86_64
  (`docProps/app.xml` inside the fixture records
  `Application = LibreOffice/24.2.7.2$Linux_X86_64 LibreOffice_project/420$Build-2`).
- Produced: 2026-12-23 (Wordcraft batch574).
- Command: `soffice --headless --norestore --convert-to docx:"MS Word 2007 XML" source.html`
- SHA-256: `80ae0a4838d910449438d81a56848d0d51b5f9a9fa8259d75522e688dd574d82`
- Size: 5716 bytes.

Source `source.html` (exact):

```html
<!DOCTYPE html>
<html><head><meta charset="utf-8"><title>Wordcraft Multibyte Interop Fixture</title></head>
<body>
<p>Café — naïve <b>日本語 ß</b> Ωμέγα ☃ 𝄞 end.</p>
<p>Plain ßΩ日 tail.</p>
</body></html>
```

Resulting `word/document.xml` structure:

- Paragraph 1 (`pStyle=BodyText`): plain `"Café — naïve "` / bold
  `"日本語 "` / bold `"ß"` / plain `" Ωμέγα ☃ 𝄞 end."`.
- Paragraph 2 (`pStyle=BodyText`): three plain runs, `"Plain ßΩ"` /
  `"日 "` / `"tail."`.
- Each bold run has `w:rPr/w:b`; each run with leading or trailing space has
  `xml:space="preserve"` on `w:t`. A body-level `w:sectPr` follows paragraph 2.

Do not regenerate or re-save this fixture with wordcraft-engine or another
tool: the acceptance test asserts the original bytes are unchanged, and any
regeneration must update the SHA-256 above and this provenance note.
