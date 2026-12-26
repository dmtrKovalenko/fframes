# Thai word lists

With the `thai-dictionary` feature of fframes, a line is not broken inside a word listed
here, unless the word alone is wider than the text area, see `dictionary.rs`.
The build script deflates both files into the binary.

- `words_th.txt`: the unmodified word list of [PyThaiNLP](https://github.com/PyThaiNLP/pythainlp/blob/1d330e6f12d827205810bf25853545df33b24f2e/pythainlp/corpus/words_th.txt)
  at commit `1d330e6`, released under
  [CC0 1.0](https://github.com/PyThaiNLP/pythainlp/blob/dev/pythainlp/corpus/corpus_license.md).
- `extra_th.txt`: compounds missing from it. Add words here, not to `words_th.txt`.
