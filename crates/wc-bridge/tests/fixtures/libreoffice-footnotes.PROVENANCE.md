# Provenance: libreoffice-footnotes.docx

External-writer DOCX interop fixture for batch586. This file is **unmodified
LibreOffice Writer output**: it was not produced or re-saved by
wordcraft-engine, Microsoft Word, or any OOXML surgery. Writer exported two
distinct footnotes and a Heading1 whose size/bold live in the style definition,
not in direct run formatting.

- Writer: LibreOffice 24.2.7.2 420(Build:2), Linux x86_64
  (`docProps/app.xml` records
  `Application = LibreOffice/24.2.7.2$Linux_X86_64 LibreOffice_project/420$Build-2`).
- Produced: 2026-12-24 (coordinator, Wordcraft batch586).
- Command (from `~/workspace/wordcraft-batch586-probe`):
  `soffice --headless --norestore -env:UserInstallation=file:///home/hatch/workspace/wordcraft-batch586-probe/profile --convert-to 'docx:MS Word 2007 XML' --outdir ~/workspace/wordcraft-batch586-probe/out ~/workspace/wordcraft-batch586-probe/source.odt`
- SHA-256: `e94a4e5a58a276869535026478e15e3432cbcbca80da8fdec1ee1f1c5997fb35`
- Size: 6408 bytes.

Python `zipfile` packaged `source.odt` with `mimetype` as the first member,
stored (not compressed), containing `application/vnd.oasis.opendocument.text`
with no newline. `META-INF/manifest.xml` (exact):

```xml
<?xml version="1.0" encoding="UTF-8"?>
<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.2">
  <manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.text"/>
  <manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>
  <manifest:file-entry manifest:full-path="styles.xml" manifest:media-type="text/xml"/>
</manifest:manifest>
```

Source `styles.xml` (exact):

```xml
<?xml version="1.0" encoding="UTF-8"?>
<office:document-styles xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:version="1.2">
  <office:styles>
    <style:style style:name="Heading_1" style:display-name="Heading 1" style:family="paragraph" style:next-style-name="Text_20_Body">
      <style:text-properties fo:font-size="20pt" fo:font-weight="bold"/>
    </style:style>
    <style:style style:name="Text_20_Body" style:display-name="Text Body" style:family="paragraph">
      <style:text-properties fo:font-size="12pt"/>
    </style:style>
  </office:styles>
</office:document-styles>
```

Source `content.xml` (exact):

```xml
<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2">
  <office:body><office:text>
    <text:h text:style-name="Heading_1" text:outline-level="1">Aßx</text:h>
    <text:p text:style-name="Text_20_Body">Alpha<text:note text:id="ftn1" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>First ß note.</text:p></text:note-body></text:note> beta Gamma<text:note text:id="ftn2" text:note-class="footnote"><text:note-citation>2</text:note-citation><text:note-body><text:p>Second 日 note Ω.</text:p></text:note-body></text:note> delta.</text:p>
  </office:text></office:body>
</office:document-content>
```

Resulting package structure (coordinator-inspected, unmodified):

- `word/document.xml`: paragraph 1 `pStyle=Heading1` (`Aßx`, empty run
  `w:rPr`); paragraph 2 `pStyle=TextBody` with `Alpha`, a
  `w:footnoteReference w:id="2"` run (`FootnoteReference` character style),
  ` beta Gamma`, a `w:footnoteReference w:id="3"` run, and ` delta.`, plus a
  body-level `sectPr` with decimal footnote numbering.
- `word/footnotes.xml`: separator id 0 and continuationSeparator id 1, then
  footnote id 2 (`First ß note.`) and id 3 (`Second 日 note Ω.`), each with a
  `FootnoteText` paragraph, a `footnoteRef` run, and a tab before the text.
- `word/styles.xml`: `Heading1` carries `w:next=BodyText` and its own
  `w:b` + `w:sz w:val="40"` (20 pt bold) in the style definition; the heading
  run itself has no direct size/bold. `TextBody` is 12 pt.
- `word/_rels/document.xml.rels` relates `footnotes.xml`; `[Content_Types].xml`
  declares the footnotes part.

Do not regenerate or re-save this fixture with wordcraft-engine or another
editor. The acceptance test saves to a temporary file and checks that the
fixture bytes are unchanged. Any intentional regeneration must update the
SHA-256, size, and provenance above.
