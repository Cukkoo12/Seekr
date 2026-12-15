from seekr.textutil import chunk_text, fold, fts_query, tr_lower


def test_turkish_lowercase():
    assert tr_lower("IŞIK İSTANBUL") == "ışık istanbul"


def test_fold_unifies_variants():
    assert fold("ÇALIŞMA") == fold("calisma") == fold("çalışma") == "calisma"
    assert fold("İstanbul") == fold("istanbul")


def test_fts_query_quotes_and_prefix():
    assert fts_query('bütçe "rapor') == '"butce" "rapor"*'
    assert fts_query("   ") == ""
    assert fts_query("AND OR NOT") == '"and" "or" "not"*'


def test_chunk_overlap_and_indices():
    text = " ".join(f"k{i}" for i in range(100))
    ch = chunk_text(text, size=40, overlap=10)
    assert [c.index for c in ch] == list(range(len(ch)))
    assert ch[0].text.split()[-10:] == ch[1].text.split()[:10]
    assert ch[-1].text.endswith("k99")


def test_chunk_empty():
    assert chunk_text("   \n ") == []


def test_words_with_tokens_matches_per_word_tokens():
    from seekr.textutil import tokens, words_with_tokens
    text = "ÇALIŞMA İstanbul'da  kitaplarımız café Ünite"
    words, wt = words_with_tokens(text)
    assert words == text.split()
    assert wt == [tokens(w) for w in words]
