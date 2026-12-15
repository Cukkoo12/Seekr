# PyInstaller: `pyinstaller packaging/seekr.spec`  →  dist/Seekr/Seekr.exe
from PyInstaller.utils.hooks import collect_all, collect_submodules

datas, binaries, hiddenimports = [], [], []
for pkg in ("onnxruntime", "tokenizers"):
    d, b, h = collect_all(pkg)
    datas += d; binaries += b; hiddenimports += h
# Windows built-in OCR bindings (namespace packages, so collect them explicitly)
hiddenimports += collect_submodules("winrt")
datas += [("../src/seekr/ui/assets/icon.png", "seekr/ui/assets")]

a = Analysis(
    ["launcher.py"],
    pathex=["../src"],
    binaries=binaries,
    datas=datas,
    hiddenimports=hiddenimports + ["docx", "pypdf", "watchdog"],
    excludes=["tkinter", "matplotlib", "PySide6.QtWebEngineCore", "PySide6.QtQml",
              "PySide6.Qt3DCore", "PySide6.QtMultimedia", "PySide6.QtNetwork",
              # optional OCR fallback and dev-only packages must not be bundled
              "cv2", "rapidocr_onnxruntime", "onnx", "shapely", "scipy", "pytest", "ruff"],
)

# Files Seekr never needs: Qt's software OpenGL (20 MB), Qt translations, network plugins
_DROP = ("opengl32sw.dll", "qt6network.dll", "qtnetwork", "/translations/", "/tls/",
         "/networkinformation/")


def _keep(entry):
    name = entry[0].replace("\\", "/").lower()
    return not any(part in name for part in _DROP)


a.binaries = [e for e in a.binaries if _keep(e)]
a.datas = [e for e in a.datas if _keep(e)]

pyz = PYZ(a.pure)
exe = EXE(pyz, a.scripts, [], exclude_binaries=True, name="Seekr", console=False, icon="seekr.ico")
coll = COLLECT(exe, a.binaries, a.datas, name="Seekr")
