/**
 * ClearCode Lexer (v0.1)
 *
 * Tokenizes `.clear` source into numbers, durations, interpolated strings,
 * identifiers/keywords, operators, and punctuation with line/column metadata.
 */

const KEYWORDS = new Set([
  'let', 'fn', 'return', 'if', 'else', 'for', 'in', 'match',
  'true', 'false', 'none', 'and', 'or', 'not',
]);

export function tokenize(source) {
  const tokens = [];
  let i = 0;
  let line = 1;
  let col = 1;

  const push = (type, value, l = line, c = col) => tokens.push({ type, value, line: l, col: c });
  const advance = () => {
    const ch = source[i++];
    if (ch === '\n') { line++; col = 1; } else { col++; }
    return ch;
  };

  while (i < source.length) {
    const ch = source[i];
    const startLine = line;
    const startCol = col;

    // Whitespace (preserve newlines as statement separators? Parser handles expression continuations)
    if (ch === ' ' || ch === '\t' || ch === '\r' || ch === '\n') {
      advance();
      continue;
    }

    // Comments
    if (ch === '/' && source[i + 1] === '/') {
      while (i < source.length && source[i] !== '\n') advance();
      continue;
    }
    if (ch === '/' && source[i + 1] === '*') {
      advance(); advance();
      while (i < source.length && !(source[i] === '*' && source[i + 1] === '/')) advance();
      if (i < source.length) { advance(); advance(); }
      continue;
    }

    // String literals ("..." supports `{expr}` interpolation; '...' is raw)
    if (ch === '"' || ch === "'") {
      const quote = advance();
      let raw = '';
      while (i < source.length && source[i] !== quote) {
        if (source[i] === '\\') {
          advance();
          const esc = advance();
          if (esc === 'n') raw += '\n';
          else if (esc === 't') raw += '\t';
          else if (esc === '"') raw += '"';
          else if (esc === "'") raw += "'";
          else if (esc === '\\') raw += '\\';
          else raw += esc ?? '';
        } else {
          raw += advance();
        }
      }
      if (source[i] !== quote) {
        throw new SyntaxError(`Unclosed string at ${startLine}:${startCol}`);
      }
      advance();
      push(quote === '"' ? 'string' : 'raw_string', raw, startLine, startCol);
      continue;
    }

    // Numbers & Durations (`150ms`, `30s`, `5m`)
    if (/[0-9]/.test(ch)) {
      let numStr = '';
      while (i < source.length && /[0-9.]/.test(source[i])) numStr += advance();
      if (source.slice(i, i + 2) === 'ms') {
        advance(); advance();
        push('number', Number(numStr), startLine, startCol);
      } else if (source[i] === 's' && !/[A-Za-z0-9_$]/.test(source[i + 1] || '')) {
        advance();
        push('number', Number(numStr) * 1000, startLine, startCol);
      } else if (source[i] === 'm' && !/[A-Za-z0-9_$]/.test(source[i + 1] || '')) {
        advance();
        push('number', Number(numStr) * 60_000, startLine, startCol);
      } else {
        push('number', Number(numStr), startLine, startCol);
      }
      continue;
    }

    // Identifiers & Keywords
    if (/[A-Za-z_$]/.test(ch)) {
      let id = '';
      while (i < source.length && /[A-Za-z0-9_$]/.test(source[i])) id += advance();
      if (KEYWORDS.has(id)) push('kw', id, startLine, startCol);
      else push('ident', id, startLine, startCol);
      continue;
    }

    // Two-char operators
    const two = source.slice(i, i + 2);
    if (['==', '!=', '<=', '>=', '&&', '||', '??', '?.', '=>', '+=', '-=', '*=', '/='].includes(two)) {
      advance(); advance();
      push('op', two, startLine, startCol);
      continue;
    }

    // Single-char operators & punctuation
    if ('+-*/%<>=!?:.,()[]{}'.includes(ch)) {
      advance();
      push(ch === ';' ? 'semi' : 'punct', ch, startLine, startCol);
      continue;
    }
    if (ch === ';') {
      advance();
      continue;
    }

    throw new SyntaxError(`Unexpected character '${ch}' at ${startLine}:${startCol}`);
  }

  push('eof', null, line, col);
  return tokens;
}
