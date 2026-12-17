# ClearCode Language Specification (v0.1)

> **Status**: Draft SSOT (v0.1)  
> **Ecosystem**: Core language for [ClearUI](https://github.com/gwhitdev/clearui) and [ClearView](https://github.com/gwhitdev/clearview)

ClearCode (`.clear`) is a **plain-English, deterministic, sandboxed, reactive programming language**. It shares the exact vocabulary and ethos of ClearUI so beginners can learn one language for UI, routing, APIs, and logic — while giving advanced engineers a portable core that compiles to JavaScript, WebAssembly, binary bytecode, or native code.

---

## 1. Design Principles

1. **Plain English, Zero Jargon**: One canonical keyword per concept (`let`, `live`, `auto`, `fn`, `load`, `stream`, `action`, `shape`, `if`, `else`, `for`, `match`, `when`, `before`, `after`, `deny`, `reply`).
2. **Safe & Sandboxed by Default**: Every ClearCode VM enforces bounded execution steps and bounded memory. No `eval`, no prototype pollution, no ambient access to the OS or filesystem unless capabilities are explicitly granted.
3. **100% Portable Semantics**: A ClearCode program must produce the **exact same result** whether evaluated by the JS reference VM, the native Rust ClearView VM, or a WASM module.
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
- **Numbers**: `42`, `3.14`, `-7` (IEEE-754 64-bit float, portable across JS/Rust/WASM).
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
1. Member & Call: `a.b`, `a?.b`, `a[i]`, `f(x)`
2. Unary: `!x`, `not x`, `-x`
3. Multiplicative: `*`, `/`, `%`
4. Additive: `+`, `-`
5. Relational: `<`, `<=`, `>`, `>=`
6. Equality: `==`, `!=` *(strict value equality — never JS's loose `"" == 0` traps!)*
7. Logical AND: `&&`, `and`
8. Logical OR: `||`, `or`
9. Fallback (Nullish): `??` (`user.nickname ?? "Anonymous"`)
10. Ternary: `cond ? a : b`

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

## 6. Portable Standard Library (v0.1)

Every ClearCode VM (JS, Rust, WASM) implements this exact minimal standard library so `.clear` programs behave identically everywhere:

| Type | Built-In Properties & Methods |
| :--- | :--- |
| **String** | `.length`, `.trim()`, `.lower()`, `.upper()`, `.includes(s)`, `.startsWith(s)`, `.endsWith(s)`, `.split(sep)`, `.replace(a, b)`, `.slice(start, end?)` |
| **List** | `.length`, `.filter(fn)`, `.map(fn)`, `.find(fn)`, `.any(fn)`, `.all(fn)`, `.push(v)`, `.unshift(v)`, `.join(sep)`, `.slice(start, end?)`, `.includes(v)` |
| **Object** | `keys(obj)`, `values(obj)` |
| **Math / Conversion** | `str(v)`, `num(v)`, `bool(v)`, `min(a, b)`, `max(a, b)`, `round(n)`, `floor(n)`, `ceil(n)`, `abs(n)` |
| **I/O (Capability-Gated)** | `print(v)` |

---

## 7. Sandboxed Execution Guarantees

Every compliant ClearCode VM **must** enforce:
1. **Step Budget** (`maxSteps`, default `100_000`): Aborts infinite loops deterministically with a `ClearCodeLimitError` instead of freezing a browser tab or server worker.
2. **Strict Equality**: `==` never coerces `"0" == false` or `"" == 0`.
3. **No Ambient Globals**: Code cannot touch `window`, `document`, `process`, or `fs` unless explicitly injected into the VM's capability scope.
4. **No Prototype Traversal**: Property access ignores inherited JS prototype chains (`__proto__`, `constructor`, `prototype` are blocked in sandboxed VMs).
