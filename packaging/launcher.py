import os
import sys


def selftest() -> int:
    """`SEEKR_SELFTEST=<report file>`: verify that the frozen app has everything it needs."""
    report = os.environ["SEEKR_SELFTEST"]
    lines, ok = [], True

    def step(name, fn):
        nonlocal ok
        try:
            lines.append(f"ok   {name}: {fn()}")
        except Exception as e:  # noqa: BLE001
            ok = False
            lines.append(f"FAIL {name}: {type(e).__name__}: {e}")

    def window():
        from PySide6.QtWidgets import QApplication

        from seekr.ui.app import MainWindow
        app = QApplication.instance() or QApplication([])
        w = MainWindow()
        w.box.setText("test")
        w.run_search()
        app.processEvents()
        return f"search box ok, language={w.lang_menu.title()}"

    def ocr_backend():
        from seekr.extract import ocr
        return ocr.backend()

    def docs():
        import docx
        import pypdf
        return f"python-docx {docx.__name__}, pypdf {pypdf.__version__}"

    def tokenizer_onnx():
        import onnxruntime
        import tokenizers
        return f"onnxruntime {onnxruntime.__version__}, tokenizers {tokenizers.__version__}"

    for name, fn in (("window", window), ("ocr", ocr_backend), ("documents", docs),
                     ("onnx+tokenizers", tokenizer_onnx)):
        step(name, fn)
    with open(report, "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n")
    return 0 if ok else 1


if __name__ == "__main__":
    if os.environ.get("SEEKR_SELFTEST"):
        sys.exit(selftest())
    from seekr.ui.app import main

    sys.exit(main())
