# B Clash

## 构建

需要 Rust 1.92 或更新版本：

```sh
cargo release # use upx -9
```
```sh
cargo build --release --locked
```

若修改了图标或 `assets/fonts/digits.txt`，需要：

```sh
python -m pip install fonttools
python tools/fonts.py
cargo test
```
