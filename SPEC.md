# ClearCode Language Specification (v0.1)

> **Status**: Draft SSOT (v0.1)  
> **Ecosystem**: Core language for [ClearUI](https://github.com/gwhitdev/clearui) and [ClearView](https://github.com/gwhitdev/clearview)

ClearCode (`.clear`) is a **plain-English, deterministic, sandboxed, reactive programming language**. It shares the exact vocabulary and ethos of ClearUI so beginners can learn one language for UI, routing, APIs, and logic — while giving advanced engineers one sandboxed Rust implementation that runs natively (ClearView, the CLI) and as WebAssembly in the browser (ClearUI).

---

## 1. Design Principles

1. **Plain English, Zero Jargon**: One canonical keyword per concept (`let`, `live`, `auto`, `fn`, `load`, `stream`, `action`, `shape`, `if`, `else`, `for`, `match`, `when`, `before`, `after`, `deny`, `reply`).
2. **Safe & Sandboxed by Default**: The VM enforces bounded execution steps and bounded memory. No `eval`, no prototype pollution, no ambient access to the OS or filesystem unless capabilities are explicitly granted.
3. **One Implementation, Same Result Everywhere**: There is one ClearCode VM, written in Rust. It runs natively in ClearView and the CLI, and as a WebAssembly module in browsers and ClearUI. A program gives the **exact same result** in each. There is no JavaScript VM and no compiler to JavaScript.
4. **No `null` vs `undefined` Split**: ClearCode has a single empty value: **`none`**.
5. **No Semicolon or Paren Clutter**: Newlines terminate statements; `if !cond { ... }` and `for item in list { ... }` never require outer parentheses.

---

## 2. Lexical Structure

### 2.1 Comments
```clear
// Single-line comment
/* Multi-line block comment */
```

### 2.2 Literals
- **Numbers**: `42`, `3.14`, `-7` (IEEE-754 64-bit float).
- **Strings**: `"Hello {name}!"` or `'raw text'` — double-quoted strings support inline `{expr}` interpolation.
- **Booleans**: `true`, `false`.
- **Empty Value**: `none`.
- **Durations**: `150ms`, `30s`, `5m` (compile to integer milliseconds).
- **Lists**: `[1, 2, 3]`.
- **Objects / Records**: `{ id: "1", done: false }`.

### 2.3 Reserved Keywords
```text
let     live    auto    fn      return  if      else    for     in      by
match   when    load    stream  action  instant reload  shape   wait    remember
before  after   group   layout  proxy   deny    reply   use     input   event
true    false   none    and     or      not
```
*(Both `&&`/`||`/`!` and plain-English `and`/`or`/`not` are accepted as logical operators so both beginners and experienced programmers feel immediately at home.)*

### 2.4 Line Breaks
A line break ends a statement. A statement continues onto the next line only in these cases:
- The line ends with a binary operator (`+`, `and`, `??`, `==`, ...), `=` or a compound assignment, `=>`, `?` or `:` of a ternary, or `,`.
- The line ends inside an open `(`, `[` or `{` of a call, list, object or block.
- The next line starts with `.` or `?.` (method chains), `:` (the rest of a ternary), or `else` (after the `}` of an `if`).

A line that starts with any other binary operator is a `SyntaxError`. `-` is the exception, because it is also unary: a line that starts with `-1` is a new statement.

```clear
let total = price +
  tax                        // continues: the line ends with `+`
let names = users
  .filter(u => u.active)     // continues: the line starts with `.`
let a = 1
-1                           // a new statement; `a` stays 1
let b = 1
+ 2                          // SyntaxError: put `+` at the end of the line above
```

---

## 3. Variables, Functions & Expressions

### 3.1 Local Variables & Functions
```clear
let count = 0
count = count + 1
count += 2

fn greet(name) {
  if !name { return "Hello, stranger!" }
  return "Hello, {name}!"
}

// Concise lambda expressions
let double = x => x * 2
let add = (a, b) => a + b
```

### 3.2 Operators & Precedence (Highest to Lowest)
1. Member & Call: `a.b`, `a?.b.c` *(optional chaining short-circuits the entire chain)*, `a[i]`, `f(x)`
2. Unary: `!x`, `-x`
3. Multiplicative: `*`, `/`, `%`
4. Additive: `+`, `-`
5. Relational: `<`, `<=`, `>`, `>=` *(numbers and strings)*
6. Equality: `==`, `!=` *(strict, cycle-safe value equality — never JS's loose `"" == 0` traps!)*
7. Plain-English NOT: `not x` *(binds looser than comparisons so `not 1 == 2` is `true`)*
8. Logical AND: `&&`, `and`
9. Logical OR: `||`, `or`
10. Fallback (Nullish): `??` (`user.nickname ?? "Anonymous"`)
11. Ternary: `cond ? a : b`

### 3.3 Control Flow
```clear
// Paren-free `if` / `else`
if score >= 90 {
  grade = "A"
} else if score >= 80 {
  grade = "B"
} else {
  grade = "C"
}

// `for ... in` loop
for item in items {
  total += item.price
}

// `match` expression/statement
let label = match status {
  "open" => "In Progress"
  "done" => "Completed"
  _ => "Unknown"
}
```

---

## 4. Structural `shape` Type System

ClearCode validates external data at system boundaries (APIs, forms, streams) using lightweight structural `shape` definitions:

```ebnf
Shape      ::= ObjectType | ArrayType | Primitive
ObjectType ::= "{" ( Field ( "," Field )* ","? )? "}"
Field      ::= Ident "?"? ":" Shape
ArrayType  ::= "[" Shape "]"
Primitive  ::= "string" | "number" | "boolean" | "Date" | "any"
```

- Unknown fields are stripped automatically.
- `Date` coerces ISO-8601 strings / timestamps and rejects invalid dates.
- Mismatches produce pinpoint diagnostics: `API shape mismatch at items[0].done: expected boolean, got string`.

---

## 5. Reactive & ClearUI Primitives

When ClearCode runs inside ClearUI components, routes, or APIs, the host provides these first-class reactive & I/O constructs:
- **`live x = 0`**: Reactive signal; plain assignments (`x = 5`, `x += 1`) notify dependents automatically.
- **`auto y = x * 2`**: Memoized derived signal with automatic dependency tracking.
- **`load res = GET "/api/..." { wait, remember, shape }`**: Reactive HTTP loader with debounce, SWR cache, and cancellation.
- **`stream feed = SSE "/api/..." { mode, shape }`**: Real-time SSE/WebSocket stream.
- **`action save() { ... instant { ... } reload: [res] }`**: Mutation with race-free optimistic rebase queue.

---

## 6. Standard Library (v0.1)

The VM implements this minimal standard library, natively and in WebAssembly:

| Type | Built-In Properties & Methods |
| :--- | :--- |
| **String** | `.length`, `.trim()`, `.lower()`, `.upper()`, `.includes(s)`, `.startsWith(s)`, `.endsWith(s)`, `.split(sep)`, `.replace(a, b)`, `.slice(start, end?)` |
| **List** | `.length`, `.filter(fn)`, `.map(fn)`, `.find(fn)`, `.any(fn)`, `.all(fn)`, `.push(v)`, `.unshift(v)`, `.join(sep)`, `.slice(start, end?)`, `.includes(v)` |
| **Object** | `keys(obj)`, `values(obj)` |
| **Math / Conversion** | `str(v)`, `num(v)`, `bool(v)`, `min(a, b)`, `max(a, b)`, `round(n)`, `floor(n)`, `ceil(n)`, `abs(n)` |
| **I/O (Capability-Gated)** | `print(v)` |

---

## 7. Sandboxed Execution Guarantees

The VM **must** enforce these limits, natively and in WebAssembly:
1. **Step Budget** (`max_steps`, default `100_000`, size-weighted for large allocations): Aborts infinite loops deterministically with `ClearCodeLimitError`.
2. **Call-Depth Limit** (`max_call_depth`, default `64`): Prevents native stack overflow from deep recursion.
3. **Memory / Byte Budget** (`max_bytes`, default `16 MiB`): Prevents string/list allocation bombs from exhausting host RAM. The budget is **cumulative for one evaluation**, like `max_steps`: every allocation adds to it, and memory that becomes free is not subtracted. What counts is how much a program allocates, not when memory is freed, so the rule is simple to state and to test. A program that allocates and discards 2 MiB nine times fails even though it never holds more than 2 MiB. A host that runs long-lived reactive code gets a fresh budget for each evaluation, for example one per event. The exact byte cost of each allocation is an implementation detail and can change between versions. Converting a value to a string (interpolation, `str`, `print`, `+`, `join`) stops with `ClearCodeLimitError` as soon as the text would exceed the remaining budget, so lists that share sub-lists cannot expand exponentially.
4. **Cycle-Safe and Depth-Safe Printing & Equality**: Self-referencing lists/objects format as `[Circular]` / `{Circular}` and compare safely without overflowing the native stack. Printing, equality and freeing of values must not recurse once per nesting level: a list built by `l = [l]` in a loop can be tens of thousands of levels deep within the step budget.
5. **Nesting Limit** (fixed at `256`, not configurable): Source whose blocks or expressions nest deeper than 256 levels is rejected with a `SyntaxError` before it runs. Nesting counts parentheses, lists, objects, blocks, `else if` links, lambdas, call arguments, unary prefixes, assignment chains, string interpolation, and each operator in a chain such as `1 + 1 + 1`.
6. **Capability-Gated I/O**: `print(v)` is disabled by default unless `allow_print` is explicitly granted by the host.
7. **Strict Equality & No Prototype Traversal**: `==` never coerces `"0" == false` or `"" == 0`, and `__proto__`, `constructor`, `prototype` are blocked.

---

## 8. JavaScript-Compatible Semantics

ClearCode values cross into JavaScript in the browser (ClearUI), and DOM strings are UTF-16. So the VM follows JavaScript's rules for numbers and strings:
- **Numbers**: IEEE-754 `f64` (supports scientific notation `1e3`, `1.5e-2`). `1 / 0` formats as `"Infinity"`, `-1 / 0` as `"-Infinity"`, `NaN` as `"NaN"`, `-0.0` as `"0"`.
- **Number to string**: Exactly JS `Number.prototype.toString()`: the fewest digits that convert back to the same number, and an exact tie between two such forms takes the even last digit (`744106116989913.25` gives `"744106116989913.2"`). Exponent notation is used from `1e21` up and below `1e-6`: `str(1e21) == "1e+21"`, `str(0.000001) == "0.000001"`, `str(1e-7) == "1e-7"`.
- **`round(n)`**: Ties round toward `+Infinity` (JS `Math.round` semantics: `round(-2.5) == -2`).
- **`num(v)`**: `num(true) == 1`, `num(false) == 0`, `num(none) == 0`. A string converts exactly as JavaScript's `Number(s)`: surrounding whitespace is ignored, `num("") == 0`, `num(" 42 ") == 42`, `num("1e3") == 1000`, `num("0x10") == 16` (also `0o` and `0b`, without a sign), `num("Infinity")` is `Infinity`; anything else, such as `"inf"` or `"1_000"`, is `NaN`.
- **`min()` / `max()`**: Non-number arguments are ignored. With no numeric arguments, `min()` returns `Infinity` and `max()` returns `-Infinity`. As in JavaScript, the result is `NaN` if any argument is `NaN`, and `-0` counts as smaller than `0`.
- **Strings**: `.length` and `.slice(start, end?)` operate on UTF-16 code units (JS parity: `"😀".length == 2`). `"ab".split("")` returns `["a", "b"]`; it splits into UTF-16 code units, so an emoji becomes two `�` items (see the next rule).
- **Strings are always well-formed**: A string never holds half of a UTF-16 surrogate pair. When `.slice` cuts a pair (an emoji, for example), each half that is cut off becomes U+FFFD `�`: `"😀abc".slice(1, 3) == "�a"`. This is the same result as JavaScript's `"😀abc".slice(1, 3).toWellFormed()`.
- **Indexing**: Negative, fractional, or out-of-bounds list reads return `none`. Unknown properties/methods on `String` and `List` throw a runtime error.
- **Block Expressions**: Both `match` block arms and lambda blocks evaluate to their last expression when no explicit `return` is executed; `return` inside a `match` arm exits the enclosing function.

---

## 9. VM Implementation & Conformance Rules

Every change to the VM **must** keep these engineering invariants:
1. **Default-Option Sandbox Verification**: Sandbox limits (`max_steps`, `max_call_depth`, `max_bytes`, cycle safety, capability-gated `print`) must hold under default `EvalOptions` — never rely on artificially lowered test limits.
2. **Fail Loudly (No Silent Fallbacks)**: Unknown properties/methods on built-in types (`String`, `List`), unclosed comments/strings, missing commas, duplicate parameters, and invalid interpolations must produce explicit `SyntaxError` or `RuntimeError` diagnostics rather than returning `none`.
3. **Checked Indexing & Bounds**: List indexing and slicing must never truncate floats or wrap negative numbers (`n as usize`); invalid read indices return `none`, and invalid write indices throw `RuntimeError`.
4. **Significant Newlines & Full Keyword Reservation**: Newlines terminate statements (§1.5), and all 36 keywords in §2.3 must be reserved by every lexer.
5. **Single-Source Conformance**: The test suite executes `conformance/tests.json` directly (no hand-copied test duplicates), natively and in WebAssembly, and every new feature or bug fix must ship with both happy-path and adversarial/error-path tests.
6. **WebAssembly Compatibility**: The library must build for `wasm32-unknown-unknown` and pass the test suite on `wasm32-wasip1`. It must not use threads or touch the filesystem, processes or environment variables (the CLI in `src/main.rs` may). A WASM module has a 1 MiB stack by default, so every limit in §7 must hold on a 1 MiB stack in a release build.

---

## 10. Static Checks (`clearcode check` and Editors)

`clearcode check` and the language server analyse a program without running it. The rules match the VM, so a warning points at code that fails or misbehaves when it runs. Test cases: `conformance/analysis.json`.

**Scopes.** The root scope holds the built-in functions (§6) and the top-level names. Every `{ }` block is a scope; a function or lambda adds a scope for its parameters, and a `for` loop adds one for its loop variable. `let x` again in the same scope reassigns the same variable.

**Visibility.** Code that runs straight away can use a name only after the statement that declares it. A function or lambda body runs later, when it is called, so it can use every name of the scopes around it, including names declared after it. This makes recursion and mutual recursion work.

| Code | Severity | Meaning |
| :--- | :--- | :--- |
| `syntax` | error | The program does not parse. After an error, checking continues with the next statement, so one run reports every syntax error. |
| `unknown-name` | warning | A name that no scope declares (often a typo: `prnt`). |
| `use-before-declaration` | warning | Straight-line code uses a name before its `let` or `fn`. |
| `assign-undeclared` | warning | `x = ...` where no scope declares `x`. Use `let x = ...`. |

`clearcode check --json <file>` prints the diagnostics as a JSON array of `{severity, code, message, line, col, end_line, end_col}`, with 1-based lines and character columns. It exits with status 1 when there is an error, and 0 when there are only warnings.

---

## 11. Formatting (`clearcode fmt` and Editors)

`clearcode fmt <file>` rewrites a file in the standard layout; `clearcode fmt --check <file>` only reports whether it is formatted (exit status 1 if not). Editors format through the language server. The formatter changes only whitespace that cannot change what a program means, and refuses code that does not parse:

- Each line is indented by its bracket depth (two spaces per level by default; editors may ask for another indent), plus one level for a line that continues the previous one: it starts with `.`, `?.`, `?` or `:`, or the previous line ends with an operator.
- Trailing whitespace is removed, runs of blank lines become one, blank lines at the start are removed, and the file ends with exactly one line break. `\r\n` line breaks are kept.
- Spacing inside a line is left as written. Lines inside a multi-line string or block comment are left exactly as written.

The formatted program always has the same tokens as the original.
