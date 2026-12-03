---
title: Noiets formatting showcase
created_at: 2026-12-03
tags: [demo, reference]
---

# Heading 1

Put the caret on any line to see its raw source. Move it away to see the line rendered.

## Heading 2

### Heading 3

#### Heading 4

##### Heading 5

###### Heading 6

## Inline styles

Plain text, **bold**, *italic*, _also italic_, ***bold italic***, __underline__, ~~strikethrough~~ and ==highlight==.

Nested: **bold with *italic* inside**, **bold with __underline__ inside**, *italic with `code` inside*, and ==highlight with **bold**==.

Inline code: `let answer = 42;` and with backticks inside: `` a`b ``.

Escapes stay literal: \*not italic\*, \#not-a-tag, \`not code\`.

## Links

A markdown link: [Zed](https://zed.dev). A link with **bold** text: [**GPUI** docs](https://gpui.rs).

A bare URL: https://example.com/path?query=1.

Wiki links: [[Project Nil]], with an alias [[Project Nil|my project]], and with a heading [[Productivity#Morning]].

## Tags

#reading #coding #japanese #exercise #proj/sub #dev-2

Tags also work in other places:

- A list item with #reading
- [ ] A task with #coding

> A quote with #japanese

Not tags: #123, c#4x, (#nope).

## Lists

- Unordered item with a dash
* Unordered item with a star
+ Unordered item with a plus
- A long item that wraps onto a second row so you can see how continuation rows are laid out relative to the bullet and the first row of text
  - Nested item
    - Deeper nested item

1. First ordered item
2. Second ordered item
10. Tenth ordered item
1) Ordered with a parenthesis

## Tasks

- [ ] Open task
- [x] Done task
- [X] Done task with a capital X
- [ ] Task with **bold**, `code` and a [link](https://example.com)
1. [ ] Ordered open task
2. [x] Ordered done task

## Quotes

> A single-line quote.

> A longer quote that wraps onto more than one row, so you can see the bar span the whole height of the paragraph and the text stay in Libron.
> A second marked line with **bold** and *italic*.
a lazy continuation line without a marker

> > A nested quote marker.

## Rules

Above the rule.

---

Between rules.

***

Below the rules.

## Code

```rust
// A comment
fn main() {
    let numbers = vec![1, 2, 3];
    let total: i32 = numbers.iter().sum();
    println!("total = {total}");
}
```

```python
# A comment
def greet(name: str) -> str:
    return f"Hello, {name}!"

print(greet("Noiets"))
```

```swift
struct Note {
    let title: String
    var tags: [String] = []
}
```

```js
const items = [1, 2, 3].map((n) => n * 2); // doubled
```

```sh
git tag v0.2.0 && git push origin v0.2.0
```

```json
{ "name": "noiets", "version": "0.1.0", "private": true }
```

```
A fence with no language label.
A very long line of code that should wrap inside the band rather than run past its right edge, keeping the same padding on every side.
```

~~~~text
A tilde fence that is four characters long.
~~~~

## Tables

| Key | Action | Tag |
|---|---|---|
| ⌘O | Quick-open saved views | #reading |
| ⌘P | Command palette | #coding |
| Esc | Vim normal mode | |

| Left | Centre | Right |
|:---|:---:|---:|
| a | b | c |
| a longer cell | **markup stays literal** | `code` too |

## Images

![Noiets logo](../App/Resources/Logo.png)

An image followed by text stays as source: ![logo](../App/Resources/Logo.png) like this.

## Math

Inline math: $e^{i\pi} + 1 = 0$ and $\frac{a+b}{c-d}$. Money is not math: $5 or $1,299.99.

Single-line display math:
$$\int_0^1 x^2 \, dx$$

$$
\sum_{i=1}^{n} i = \frac{n(n+1)}{2}
$$

A matrix $\begin{pmatrix}a&b\\c&d\end{pmatrix}$ stays together when wrapped.

$$
\begin{aligned}
f(x) &= x^2 + 2x + 1 \\
     &= (x+1)^2
\end{aligned}
$$

Invalid LaTeX stays readable as source: $\frac{1}{}\unknownCommand$.

## Mermaid

```mermaid
flowchart TD
    A[Start] --> B{Rendered?}
    B -->|Yes| C[Show preview]
    B -->|No| D[Show source]
```

```mermaid
sequenceDiagram
    participant E as Editor
    participant R as Renderer
    E->>R: Typeset diagram
    R-->>E: Preview ready
```

Invalid Mermaid stays as a code block:

```mermaid
not a diagram
```

## Other scripts

Armenian: Բարեւ աշխարհ. Japanese: 日本語の入力も試してみてください。 Chinese: 中文也可以输入。 Emoji: 🙂 👩🏽‍💻 🌱.

## Line breaks

A paragraph is one line in the file, however long it is. This one is long enough to wrap several times in a normal window, which lets you check that moving up and down with the arrow keys keeps the caret in the same horizontal position across wrapped rows, and that Command-Left and Command-Right go to the ends of the row you can see.

The end.
