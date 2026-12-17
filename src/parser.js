/**
 * ClearCode Recursive-Descent Parser (v0.1)
 *
 * Parses ClearCode tokens into a clean, language-agnostic JSON AST.
 */

import { tokenize } from './lexer.js';

export function parse(source) {
  const tokens = tokenize(source);
  let pos = 0;

  const peek = (offset = 0) => tokens[pos + offset] || tokens[tokens.length - 1];
  const at = (type, value = undefined) => {
    const t = peek();
    return t.type === type && (value === undefined || t.value === value);
  };
  const next = () => tokens[pos++];
  const expect = (type, value = undefined) => {
    const t = peek();
    if (!at(type, value)) {
      throw new SyntaxError(
        `Expected ${value ?? type} at ${t.line}:${t.col}, got '${t.value ?? t.type}'`
      );
    }
    return next();
  };

  function parseProgram() {
    const body = [];
    while (!at('eof')) body.push(parseStatement());
    return { type: 'Program', body };
  }

  function parseBlock() {
    expect('punct', '{');
    const body = [];
    while (!at('punct', '}') && !at('eof')) {
      body.push(parseStatement());
    }
    expect('punct', '}');
    return { type: 'Block', body };
  }

  function parseStatement() {
    if (at('kw', 'let')) {
      next();
      const name = expect('ident').value;
      expect('punct', '=');
      const init = parseExpression();
      return { type: 'LetDecl', name, init };
    }

    if (at('kw', 'fn')) {
      next();
      const name = expect('ident').value;
      expect('punct', '(');
      const params = [];
      while (!at('punct', ')')) {
        params.push(expect('ident').value);
        if (at('punct', ',')) next();
      }
      expect('punct', ')');
      const body = parseBlock();
      return { type: 'FnDecl', name, params, body };
    }

    if (at('kw', 'return')) {
      next();
      if (at('punct', '}') || at('eof')) return { type: 'ReturnStmt', value: null };
      return { type: 'ReturnStmt', value: parseExpression() };
    }

    if (at('kw', 'if')) {
      next();
      const test = parseExpression();
      const consequent = parseBlock();
      let alternate = null;
      if (at('kw', 'else')) {
        next();
        alternate = at('kw', 'if') ? parseStatement() : parseBlock();
      }
      return { type: 'IfStmt', test, consequent, alternate };
    }

    if (at('kw', 'for')) {
      next();
      const item = expect('ident').value;
      expect('kw', 'in');
      const iterable = parseExpression();
      const body = parseBlock();
      return { type: 'ForStmt', item, iterable, body };
    }

    const expr = parseExpression();
    return { type: 'ExprStmt', expr };
  }

  function parseExpression() {
    return parseAssignment();
  }

  function parseAssignment() {
    const left = parseTernary();
    if (at('punct', '=') || (peek().type === 'op' && ['+=', '-=', '*=', '/='].includes(peek().value))) {
      const op = next().value;
      const right = parseAssignment();
      return { type: 'AssignExpr', op, left, right };
    }
    return left;
  }

  function parseTernary() {
    const cond = parseNullish();
    if (at('punct', '?')) {
      next();
      const consequent = parseExpression();
      expect('punct', ':');
      const alternate = parseExpression();
      return { type: 'TernaryExpr', cond, consequent, alternate };
    }
    return cond;
  }

  function parseNullish() {
    let left = parseOr();
    while (at('op', '??')) {
      next();
      left = { type: 'BinaryExpr', op: '??', left, right: parseOr() };
    }
    return left;
  }

  function parseOr() {
    let left = parseAnd();
    while (at('op', '||') || at('kw', 'or')) {
      next();
      left = { type: 'BinaryExpr', op: '||', left, right: parseAnd() };
    }
    return left;
  }

  function parseAnd() {
    let left = parseEquality();
    while (at('op', '&&') || at('kw', 'and')) {
      next();
      left = { type: 'BinaryExpr', op: '&&', left, right: parseEquality() };
    }
    return left;
  }

  function parseEquality() {
    let left = parseComparison();
    while (at('op', '==') || at('op', '!=')) {
      const op = next().value;
      left = { type: 'BinaryExpr', op, left, right: parseComparison() };
    }
    return left;
  }

  function parseComparison() {
    let left = parseAdditive();
    while (at('punct', '<') || at('punct', '>') || at('op', '<=') || at('op', '>=')) {
      const op = next().value;
      left = { type: 'BinaryExpr', op, left, right: parseAdditive() };
    }
    return left;
  }

  function parseAdditive() {
    let left = parseMultiplicative();
    while (at('punct', '+') || at('punct', '-')) {
      const op = next().value;
      left = { type: 'BinaryExpr', op, left, right: parseMultiplicative() };
    }
    return left;
  }

  function parseMultiplicative() {
    let left = parseUnary();
    while (at('punct', '*') || at('punct', '/') || at('punct', '%')) {
      const op = next().value;
      left = { type: 'BinaryExpr', op, left, right: parseUnary() };
    }
    return left;
  }

  function parseUnary() {
    if (at('punct', '!') || at('kw', 'not')) {
      next();
      return { type: 'UnaryExpr', op: '!', arg: parseUnary() };
    }
    if (at('punct', '-')) {
      next();
      return { type: 'UnaryExpr', op: '-', arg: parseUnary() };
    }
    return parsePostfix();
  }

  function parsePostfix() {
    let expr = parsePrimary();
    while (true) {
      if (at('punct', '.') || at('op', '?.')) {
        const optional = next().value === '?.';
        const prop = next().value;
        expr = { type: 'MemberExpr', object: expr, prop, optional };
      } else if (at('punct', '[')) {
        next();
        const index = parseExpression();
        expect('punct', ']');
        expr = { type: 'IndexExpr', object: expr, index };
      } else if (at('punct', '(')) {
        next();
        const args = [];
        while (!at('punct', ')')) {
          args.push(parseExpression());
          if (at('punct', ',')) next();
        }
        expect('punct', ')');
        expr = { type: 'CallExpr', callee: expr, args };
      } else {
        break;
      }
    }
    return expr;
  }

  function parseInterpolatedString(raw) {
    const parts = [];
    let i = 0;
    while (i < raw.length) {
      const open = raw.indexOf('{', i);
      if (open === -1) {
        parts.push({ type: 'Literal', value: raw.slice(i) });
        break;
      }
      if (open > i) parts.push({ type: 'Literal', value: raw.slice(i, open) });
      let depth = 1;
      let k = open + 1;
      while (k < raw.length && depth > 0) {
        if (raw[k] === '{') depth++;
        else if (raw[k] === '}') depth--;
        k++;
      }
      if (depth !== 0) throw new SyntaxError('Unclosed {expr} inside string interpolation');
      const innerSrc = raw.slice(open + 1, k - 1);
      const innerAst = parse(innerSrc);
      if (innerAst.body[0]?.type === 'ExprStmt') {
        parts.push(innerAst.body[0].expr);
      }
      i = k;
    }
    if (parts.length === 0) return { type: 'Literal', value: '' };
    if (parts.length === 1 && parts[0].type === 'Literal') return parts[0];
    return { type: 'TemplateExpr', parts };
  }

  function parseMatchExpr() {
    expect('kw', 'match');
    const subject = parseExpression();
    expect('punct', '{');
    const arms = [];
    while (!at('punct', '}') && !at('eof')) {
      let pattern;
      if (at('ident', '_')) {
        next();
        pattern = { type: 'Wildcard' };
      } else {
        pattern = parseExpression();
      }
      expect('op', '=>');
      const body = at('punct', '{') ? parseBlock() : parseExpression();
      arms.push({ pattern, body });
      if (at('punct', ',')) next();
    }
    expect('punct', '}');
    return { type: 'MatchExpr', subject, arms };
  }

  function parsePrimary() {
    const t = peek();

    if (t.type === 'number') { next(); return { type: 'Literal', value: t.value }; }
    if (t.type === 'raw_string') { next(); return { type: 'Literal', value: t.value }; }
    if (t.type === 'string') { next(); return parseInterpolatedString(t.value); }
    if (at('kw', 'true')) { next(); return { type: 'Literal', value: true }; }
    if (at('kw', 'false')) { next(); return { type: 'Literal', value: false }; }
    if (at('kw', 'none')) { next(); return { type: 'Literal', value: null }; }
    if (at('kw', 'match')) return parseMatchExpr();

    // Single-param lambda: `x => expr` or `x => { ... }`
    if (t.type === 'ident' && peek(1).type === 'op' && peek(1).value === '=>') {
      const param = next().value;
      next(); // skip =>
      const body = at('punct', '{') ? parseBlock() : parseExpression();
      return { type: 'LambdaExpr', params: [param], body };
    }

    if (t.type === 'ident') {
      next();
      return { type: 'Ident', name: t.value };
    }

    // Parenthesized expression OR multi-param lambda `(a, b) => ...`
    if (at('punct', '(')) {
      // Lookahead for lambda parameter list
      let look = pos + 1;
      const params = [];
      let isLambda = true;
      while (tokens[look] && !(tokens[look].type === 'punct' && tokens[look].value === ')')) {
        if (tokens[look].type === 'ident') {
          params.push(tokens[look].value);
          look++;
          if (tokens[look]?.type === 'punct' && tokens[look].value === ',') look++;
        } else {
          isLambda = false;
          break;
        }
      }
      if (
        isLambda &&
        tokens[look]?.type === 'punct' &&
        tokens[look].value === ')' &&
        tokens[look + 1]?.type === 'op' &&
        tokens[look + 1].value === '=>'
      ) {
        pos = look + 2; // skip ')' and '=>'
        const body = at('punct', '{') ? parseBlock() : parseExpression();
        return { type: 'LambdaExpr', params, body };
      }

      next(); // skip '('
      const inner = parseExpression();
      expect('punct', ')');
      return inner;
    }

    // List literal `[1, 2, 3]`
    if (at('punct', '[')) {
      next();
      const items = [];
      while (!at('punct', ']')) {
        items.push(parseExpression());
        if (at('punct', ',')) next();
      }
      expect('punct', ']');
      return { type: 'ListExpr', items };
    }

    // Object literal `{ id: "1", done: false }`
    if (at('punct', '{')) {
      next();
      const entries = [];
      while (!at('punct', '}')) {
        const keyTok = next();
        const key = keyTok.value;
        if (at('punct', ':')) {
          next();
          const value = parseExpression();
          entries.push({ key, value });
        } else {
          // Shorthand `{ id }`
          entries.push({ key, value: { type: 'Ident', name: key } });
        }
        if (at('punct', ',')) next();
      }
      expect('punct', '}');
      return { type: 'ObjectExpr', entries };
    }

    throw new SyntaxError(`Unexpected token '${t.value ?? t.type}' at ${t.line}:${t.col}`);
  }

  return parseProgram();
}
