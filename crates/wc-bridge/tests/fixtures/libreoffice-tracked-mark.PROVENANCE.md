# Provenance: libreoffice-tracked-mark.docx

External DOCX interop fixture for batch585, not produced by wordcraft-engine or
Microsoft Word. LibreOffice Writer exported the base package, including Ben's
tracked insertion. This is **not unmodified Writer output**: one documented
OOXML insertion adds Ana's tracked paragraph-mark deletion, which Writer
omitted when exporting the tested ODF encodings.

- Writer: LibreOffice 24.2.7.2 420(Build:2), Linux x86_64
  (`docProps/app.xml` records
  `Application = LibreOffice/24.2.7.2$Linux_X86_64 LibreOffice_project/420$Build-2`).
- Produced: 2026-12-24 (Wordcraft batch585).
- Command (from `/tmp/wordcraft-batch585.jaLzMS6u`):
  `soffice --headless --norestore -env:UserInstallation=file:///tmp/wordcraft-batch585.jaLzMS6u/profile --convert-to docx:"MS Word 2007 XML" source.odt`
- SHA-256: `f49f99327301203de93b438a8d851cef627d11f86696d91989413c45595b6150`
- Size: 5434 bytes.

Python `zipfile` packaged `source.odt` with `mimetype` as the first member,
stored (not compressed), containing `application/vnd.oasis.opendocument.text`
with no newline. `META-INF/manifest.xml` declares an ODF 1.2 root with the same
media type and the two XML files as `text/xml`.

Source `styles.xml` (exact):

```xml
<?xml version="1.0" encoding="UTF-8"?>
<office:document-styles
    xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
    xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
    xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
    office:version="1.2">
  <office:styles>
    <style:style style:name="Heading_1" style:display-name="Heading 1" style:family="paragraph" style:next-style-name="Subtitle">
      <style:text-properties fo:font-size="20pt" fo:font-weight="bold"/>
    </style:style>
    <style:style style:name="Heading_2" style:display-name="Heading 2" style:family="paragraph" style:next-style-name="Text_20_Body">
      <style:text-properties fo:font-size="16pt" fo:font-weight="bold"/>
    </style:style>
    <style:style style:name="Subtitle" style:family="paragraph">
      <style:text-properties fo:font-size="14pt" fo:font-style="italic"/>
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
<office:document-content
    xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
    xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
    xmlns:dc="http://purl.org/dc/elements/1.1/"
    office:version="1.2">
  <office:body>
    <office:text>
      <text:tracked-changes text:track-changes="true">
        <text:changed-region text:id="ct2">
          <text:insertion>
            <office:change-info>
              <dc:creator>Ben</dc:creator>
              <dc:date>2026-12-24T11:00:00</dc:date>
            </office:change-info>
          </text:insertion>
        </text:changed-region>
      </text:tracked-changes>
      <text:h text:style-name="Heading_1" text:outline-level="1">Aßx</text:h>
      <text:h text:style-name="Heading_2" text:outline-level="2">日yΩ</text:h>
      <text:p>tail <text:change-start text:change-id="ct2"/>NEW<text:change-end text:change-id="ct2"/> end</text:p>
    </office:text>
  </office:body>
</office:document-content>
```

Writer probe (2026-12-24): `office:change-info` needs `dc:creator` and `dc:date`
child elements to preserve the insertion's metadata; attributes were ignored.
The coordinator checked four encodings of the mark deletion. None exported a
`w:del` in `word/document.xml`:

1. Merged paragraph, deletion region with an empty Heading 2 paragraph, and a
   change point at the join.
2. Same as (1), with an unstyled empty paragraph in the deletion region.
3. Change-start at the end of Heading 1 and change-end at the start of Heading 2.
4. Change point at the end of Heading 1 with Heading 2 separate.

Exact surgery: use Python `zipfile` to rewrite the package members, copying
all member contents unchanged except `word/document.xml`. In the first body
paragraph, insert the literal UTF-8 tag below immediately after the opening
`w:pPr/w:rPr` tag. This is the paragraph mark's properties, not a text run.
`CT_ParaRPr` puts `w:del` before typography such as `w:sz`; this export's mark
properties were empty (no `w:sz`), so `w:del` is their only child.

Tag-split XML diff (line breaks are for display only):

```diff
 <w:outlineLvl w:val="0"/>
 <w:rPr>
+<w:del w:id="7" w:author="Ana" w:date="2026-12-24T10:00:00Z"/>
 </w:rPr>
 </w:pPr>
```

Byte comparison verified the same 11 ZIP member names/order and all 10 other
parts byte-identical. The XML change is a 62-byte insertion at zero-based byte
offset 1082; both the prefix and suffix are unchanged.

Resulting `word/document.xml` structure:

- Paragraph 1 (`pStyle=Heading1`): `"Aßx"`; its mark carries Ana's deletion
  (`w:id="7"`, `2026-12-24T10:00:00Z`).
- Paragraph 2 (`pStyle=Heading2`): `"日"` / `"yΩ"`, with no revision.
- Paragraph 3 (`pStyle=Normal`): `"tail "` / `"NEW"` inside Ben's `w:ins`
  (`w:id="0"`, `2026-12-24T11:00:00Z`) / `" end"`. Both outer runs use
  `xml:space="preserve"`. A body-level `w:sectPr` follows.
- In the unchanged `word/styles.xml`, `Heading1` is 20 pt bold, `Heading2`
  is 16 pt bold, and Writer exported `Heading1`'s `w:next` as `BodyText`
  despite the ODF `Subtitle` successor. The unchanged `word/settings.xml`
  contains `<w:trackRevisions/>`.

Do not regenerate or re-save this fixture with wordcraft-engine or another
editor. The acceptance test saves to temporary files and checks that the
fixture bytes are unchanged. Any intentional regeneration must update the
SHA-256, size, and provenance above.
