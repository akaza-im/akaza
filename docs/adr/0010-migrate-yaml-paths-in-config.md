# 0010. 設定に残った romkan / keymap の `.yml` パスを読み込み時に `.json` へ読み替える

- Status: Accepted
- Date: 2026-12-22
- Related: #543

## Context

#543 で romkan / keymap のファイルを YAML から JSON に移行し、読み込みも JSON だけにした。一方、`~/.config/akaza/config.yml` には `romkan: /usr/share/akaza/romkan/default.yml` のようなフルパスが保存されている。移行前に設定を保存したユーザーが更新すると、このパスを JSON として読もうとして失敗し、起動できない。

`make install` は古い `.yml` を消さないので、ファイルがあるかどうかだけでは古い設定を見分けられない。

## Decision

`Config::load_from_file` で、romkan / keymap の拡張子が `.yml` / `.yaml` で、同じ場所に同名の `.json` があれば、`.json` のパスに読み替えて警告をログに出す。

- config.yml は書き換えない。akaza-conf で保存したときに新しいパスになる
- `.json` がなければ読み替えない。ユーザー自作の YAML テーブルを黙って別のものに替えないため、読み込みエラーとして扱い、ログファイルに理由を残す

## Alternatives

- **起動時に config.yml を書き換える**: 手書きのコメントや書式が失われる。古い版に戻すこともできなくなる
- **YAML の読み込みを復活させる**: 自作テーブルも動くが、2 つの形式を保守し続けることになり、JSON に移行した意味が薄れる
- **読めないときは既定のテーブルを使う**: AZIK などを使っている人の入力方式が黙って変わる

## Consequences

- 良い点: 標準のテーブルを使っているユーザーは、設定を直さずに更新できる
- 注意点: 自作の YAML テーブルは、ユーザーが JSON に変換する必要がある
