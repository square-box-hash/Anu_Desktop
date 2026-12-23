## Heading with **bold** inside

- **Bullet one** with `inline_code` and normal text
- Bullet with **bold** and `$x_{i}$` inline math: $m_1 + m_2 = \Delta$

Variables m_1 and m_2 outside code or math must remain upright, not italic.

1. **First numbered step** aligned on baseline
2. **Second numbered step** with `code_span`

Paragraph immediately preceding a horizontal rule.

---

- Bullet with a wrapped first line
  and an indented continuation line

$$
E = m_1 c^2 + \sum_{i=1}^{n} m_2^{(i)}
$$

```rust
fn check_provider(slug: &str, m_1: usize) -> String {
    format!("{slug}:{m_1}")
}
```
