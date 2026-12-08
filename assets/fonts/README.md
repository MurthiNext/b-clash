# 字体资产

运行时的字体通过 `include_bytes!` 嵌入，正文使用系统字体；这里只有图标字体和数字字体。

## 文件

| 文件 | 来源 | 说明 |
|---|---|---|
| `BClashSolid.ttf` | `source/fa-solid-900.ttf` | Font Awesome 5.15.4 Free Solid 子集，20 个 UI 图标，按 OFL 要求更名为 B Clash Solid |
| `BarlowCondensed-Digits.ttf` | `source/BarlowCondensed-SemiBold.ttf` | Barlow Condensed SemiBold 子集，数字使用 `tnum` 等宽字形 |
| `digits.txt` | - | 数字字体必须覆盖的字符清单，生成脚本与测试共用 |
| `source/fa-solid-900.ttf` | [Font Awesome 5.15.4](https://raw.githubusercontent.com/FortAwesome/Font-Awesome/5.15.4/webfonts/fa-solid-900.ttf) | 完整上游字体，SHA-256 `f9d6933d04c59a42aca30bd88eec38bb9cbeb69b1547fd550ef73eba0bce7a1a` |
| `source/BarlowCondensed-SemiBold.ttf` | [Barlow 1.408](https://raw.githubusercontent.com/google/fonts/main/ofl/barlowcondensed/BarlowCondensed-SemiBold.ttf) | 完整上游字体，SHA-256 `7b619d14bc2327509a9ef32b0890f709626f7ecc9ff61191c2a4314c5499d2d9` |

## 重新生成

```sh
python -m pip install fonttools
python tools/fonts.py
```

生成后的子集字体已提交，常规构建不需要 Python 或 fontTools。

修改 `Icon` 枚举或 `digits.txt` 后重新运行脚本，再运行 `cargo test`；测试会检查字体覆盖与数字步进。

## 许可

- Font Awesome Free：图标 CC BY 4.0，字体 SIL OFL 1.1，代码 MIT。详见 `LICENSE-fa-solid.txt`；
- Barlow：SIL OFL 1.1。详见 `LICENSE-barlow.txt`。

`BClashSolid.ttf` 是 Font Awesome 的 Modified Version，保留原始版权、版本与 OFL 元数据，并按 OFL 保留字体名要求使用独立的家族名。
