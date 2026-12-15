import pytest

from seekr import i18n
from seekr.cli import main
from seekr.i18n import STRINGS, format_location, format_via, set_lang, t


@pytest.fixture(autouse=True)
def _restore_lang():
    yield
    set_lang("en")


def test_both_languages_define_the_same_keys():
    assert STRINGS["en"].keys() == STRINGS["tr"].keys()
    for lang, table in STRINGS.items():
        assert all(v.strip() for v in table.values()), lang


def test_format_placeholders_match_between_languages():
    import string

    def fields(s):
        return {f for _, f, _, _ in string.Formatter().parse(s) if f}

    for key in STRINGS["en"]:
        assert fields(STRINGS["en"][key]) == fields(STRINGS["tr"][key]), key


def test_translate_and_fallback():
    set_lang("tr")
    assert t("cli.no_results") == "Sonuç yok."
    set_lang("en")
    assert t("cli.no_results") == "No results."
    assert set_lang("de") == "en"  # unsupported -> English


def test_locations_and_sources_are_localized():
    set_lang("en")
    assert format_location("p. 3") == "p. 3" and format_location("s. 3 (OCR)") == "p. 3 (OCR)"
    assert format_via("keyword+semantic") == "keyword + semantic"
    set_lang("tr")
    assert format_location("p. 3") == "s. 3" and format_location("OCR") == "OCR"
    assert format_via("keyword+semantic") == "kelime + anlam"
    assert format_location("custom") == "custom"


def test_env_and_setting_precedence(monkeypatch, tmp_path):
    monkeypatch.setenv("SEEKR_HOME", str(tmp_path))
    monkeypatch.delenv("SEEKR_LANG", raising=False)
    from seekr.config import save_settings
    save_settings(lang="tr")
    assert i18n.detect() == "tr"
    monkeypatch.setenv("SEEKR_LANG", "en")
    assert i18n.detect() == "en"


def test_cli_lang_flag(tmp_path, monkeypatch, capsys):
    monkeypatch.setenv("SEEKR_HOME", str(tmp_path))
    monkeypatch.setenv("SEEKR_MODEL_DIR", str(tmp_path / "none"))
    assert main(["--lang", "tr", "search", "zzzz"]) == 0
    out = capsys.readouterr()
    assert "Sonuç yok." in out.out and "anlamsal model yok" in out.err
    assert main(["--lang", "en", "search", "zzzz"]) == 0
    out = capsys.readouterr()
    assert "No results." in out.out and "no semantic model" in out.err
