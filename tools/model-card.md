---
license: mit
language:
  - tr
  - en
base_model: intfloat/multilingual-e5-small
library_name: onnx
pipeline_tag: feature-extraction
tags:
  - sentence-embeddings
  - e5
  - onnx
  - int8
  - turkish
---

# seekr-e5-small-lite

A compact copy of [`intfloat/multilingual-e5-small`](https://huggingface.co/intfloat/multilingual-e5-small)
for **Turkish and English** text, made for the local file-search app [Seekr](https://github.com/Cukkoo12/seekr).

- **What changed:** the 250k-token multilingual vocabulary was pruned to the pieces made of ASCII, Turkish letters
  and symbols (plus every single Latin character), and the embedding table was sliced to match. The transformer
  weights are untouched (int8-quantized ONNX export). Model file: ~57 MB instead of ~118 MB.
- **Quality:** for Turkish and English text the tokenization, and therefore the 384-dimensional embeddings, are
  identical to the original model (cosine similarity 1.0000 on our test set). Other languages still work through
  single characters but are tokenized into many small pieces, so quality drops for them.
- **How it was made:** `tools/prune_e5_vocab.py` in the Seekr repository reproduces these files bit for bit
  from the int8 ONNX export of the original model.
- **Usage:** same as the original E5 model: prefix queries with `query: ` and passages with `passage: `, mean-pool the
  last hidden state over the attention mask and L2-normalize.

## Files

| File | SHA-256 |
|---|---|
| `model.onnx` | `b4250c8ef123a2ac0dd95c643eca5b98181ea2bf992d8c3e7bb7c787be4a67ab` |
| `tokenizer.json` | `d828d239de2365de03a558bef98a936d64b4d3bec85b7e11fb50a9b511256f16` |

## License and attribution

Released under the **MIT license**, like the original model. All credit for the model goes to its authors:

> Liang Wang, Nan Yang, Xiaolong Huang, Linjun Yang, Rangan Majumder, Furu Wei.
> *Multilingual E5 Text Embeddings: A Technical Report.* arXiv:2402.05672, 2024.

The ONNX export used as the starting point is [`Xenova/multilingual-e5-small`](https://huggingface.co/Xenova/multilingual-e5-small).
