# layout-compare: does a document have the pages and lines of Word's?

1. `python3 -B make_documents.py out/docs` writes twelve ordinary documents (letter, report, contract, thesis ...), `make_probes.py out/probes` small ones that ask Word one question each.
2. Word's side is made by hand: upload a file to OneDrive, open it in Word for the web, File > Export > Download as PDF. That PDF is Word's own layout.
3. Our side: `node export.mjs out/docs out/ours` opens each file in the editor and saves File > Export > PDF (needs `crates/engine-wasm/pkg`).
4. `python3 -B compare.py out/word out/ours -v` aligns the words of both PDFs and says page by page where a line ends elsewhere, stands more than 1 pt elsewhere or a table line is missing. A difference counts once, where it arises, not on every line it pushes down.
5. Under "font" stand the lines with a face we lack (bold, italic, Arabic, a family without a twin of equal widths): no rule of ours is wrong there.
6. `pdf_page.py` reads the PDFs, `wordml.py` writes the `.docx` files; plain Python 3, nothing to install.
7. What was learned with it is in the native tests that name "Word's page" (`line_pitch_tests`, `squeeze_tests`, `char_fx_tests` in `crates/layout`). `make_fixture.py` puts Word's line ends of a probe into one (`word_line_ends_tests` in `crates/engine-wasm`).
8. Never commit a template of Microsoft's, a downloaded document or a PDF: only the scripts.
