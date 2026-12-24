---
title: Shop
tags: [web, rust]
---

# Shop

A small **shop** for *notebooks* and `pencils`. See the [guide](guide.md) and the
[API reference][api]. ![logo](logo.png "The logo")

## Install

1. Download the file.
2. Unpack it:

   ```bash
   tar xzf shop.tar.gz   # not a # heading
   ./shop --help
   ```

3. Run `./shop`.

## Features

- Search and filter
  - by name
  - by price
    - nested deeper
- [x] Cart
- [ ] Checkout
- Prices include VAT^[footnote text]

> **Note**
> Quotes can hold lists:
>
> - one
> - two

| Item | Qty | Price |
| :--- | :-: | ----: |
| Notebook | 2 | 12.50 |
| Pencil set | 10 | 3.20 |

Term with trailing spaces for a hard break  
next line.

<details>
<summary>More</summary>

Raw HTML is kept.

</details>

---

## Links

[api]: https://shop.example.test/api "API"
[^1]: A footnote.
