/**
 * ClearCode Sandboxed Reference VM (v0.1)
 *
 * Enforces SPEC.md guarantees:
 *   - Deterministic bounded step budget (`maxSteps`, default 100_000)
 *   - Strict value equality (`==` / `!=`) — zero JS loose coercion traps
 *   - Prototype-safe property access (`__proto__`, `constructor`, `prototype` blocked)
 *   - Zero ambient host globals (only explicit capabilities & portable stdlib)
 */

import { parse } from './parser.js';

export class ClearCodeLimitError extends Error {
  constructor(limit) {
    super(`ClearCode execution exceeded step limit (${limit}). Possible infinite loop.`);
    this.name = 'ClearCodeLimitError';
  }
}

const BLOCKED_PROPS = new Set(['__proto__', 'constructor', 'prototype']);

class ReturnSignal {
  constructor(value) {
    this.value = value;
  }
}

class Env {
  constructor(parent = null) {
    this.parent = parent;
    this.vars = new Map();
  }
  define(name, value) {
    this.vars.set(name, value);
    return value;
  }
  get(name) {
    if (this.vars.has(name)) return this.vars.get(name);
    if (this.parent) return this.parent.get(name);
    throw new ReferenceError(`Unknown variable '${name}'`);
  }
  set(name, value) {
    if (this.vars.has(name)) {
      this.vars.set(name, value);
      return value;
    }
    if (this.parent) return this.parent.set(name, value);
    throw new ReferenceError(`Cannot assign to undeclared variable '${name}'`);
  }
}

function isTruthy(v) {
  return Boolean(v);
}

function formatVal(v) {
  if (v === null || v === undefined) return 'none';
  if (typeof v === 'string') return v;
  if (typeof v === 'object') return JSON.stringify(v);
  return String(v);
}

export function evaluate(source, { maxSteps = 100_000, globals = {}, onPrint = null } = {}) {
  const ast = typeof source === 'string' ? parse(source) : source;
  const output = [];
  let steps = 0;

  function tick() {
    if (++steps > maxSteps) throw new ClearCodeLimitError(maxSteps);
  }

  const root = new Env();

  // Portable Standard Library builtins (SPEC.md Section 6)
  root.define('print', (...args) => {
    const line = args.map(formatVal).join(' ');
    output.push(line);
    if (onPrint) onPrint(line);
    return null;
  });
  root.define('keys', (obj) => (obj && typeof obj === 'object' ? Object.keys(obj) : []));
  root.define('values', (obj) => (obj && typeof obj === 'object' ? Object.values(obj) : []));
  root.define('str', (v) => formatVal(v));
  root.define('num', (v) => Number(v));
  root.define('bool', (v) => Boolean(v));
  root.define('min', (...a) => Math.min(...a));
  root.define('max', (...a) => Math.max(...a));
  root.define('round', (n) => Math.round(n));
  root.define('floor', (n) => Math.floor(n));
  root.define('ceil', (n) => Math.ceil(n));
  root.define('abs', (n) => Math.abs(n));

  for (const [k, v] of Object.entries(globals)) {
    root.define(k, v);
  }

  function invokeCallable(fn, args) {
    if (typeof fn === 'function') return fn(...args);
    if (fn && fn._clearFn) {
      const callEnv = new Env(fn.closure);
      fn.params.forEach((p, idx) => callEnv.define(p, idx < args.length ? args[idx] : null));
      if (fn.body.type === 'Block') {
        const res = evalBlock(fn.body, callEnv);
        return res instanceof ReturnSignal ? res.value : null;
      }
      return evalNode(fn.body, callEnv);
    }
    throw new TypeError(`Value is not callable`);
  }

  function getMember(obj, prop, optional) {
    if (obj === null || obj === undefined) {
      if (optional) return null;
      throw new TypeError(`Cannot read '.${prop}' of none`);
    }
    if (BLOCKED_PROPS.has(prop)) {
      throw new Error(`Access to '${prop}' is blocked in ClearCode sandbox`);
    }

    // Portable String methods
    if (typeof obj === 'string') {
      if (prop === 'length') return obj.length;
      if (prop === 'trim') return () => obj.trim();
      if (prop === 'lower') return () => obj.toLowerCase();
      if (prop === 'upper') return () => obj.toUpperCase();
      if (prop === 'includes') return (s) => obj.includes(String(s));
      if (prop === 'startsWith') return (s) => obj.startsWith(String(s));
      if (prop === 'endsWith') return (s) => obj.endsWith(String(s));
      if (prop === 'split') return (sep) => obj.split(String(sep));
      if (prop === 'replace') return (a, b) => obj.replaceAll(String(a), String(b));
      if (prop === 'slice') return (a, b) => obj.slice(a, b);
      return null;
    }

    // Portable List methods
    if (Array.isArray(obj)) {
      if (prop === 'length') return obj.length;
      if (prop === 'filter') return (cb) => obj.filter((el, idx) => isTruthy(invokeCallable(cb, [el, idx])));
      if (prop === 'map') return (cb) => obj.map((el, idx) => invokeCallable(cb, [el, idx]));
      if (prop === 'find') return (cb) => obj.find((el, idx) => isTruthy(invokeCallable(cb, [el, idx]))) ?? null;
      if (prop === 'any') return (cb) => obj.some((el, idx) => isTruthy(invokeCallable(cb, [el, idx])));
      if (prop === 'all') return (cb) => obj.every((el, idx) => isTruthy(invokeCallable(cb, [el, idx])));
      if (prop === 'push') return (v) => { obj.push(v); return obj.length; };
      if (prop === 'unshift') return (v) => { obj.unshift(v); return obj.length; };
      if (prop === 'join') return (sep = ',') => obj.map(formatVal).join(String(sep));
      if (prop === 'slice') return (a, b) => obj.slice(a, b);
      if (prop === 'includes') return (v) => obj.includes(v);
      return null;
    }

    if (typeof obj === 'object') {
      return Object.prototype.hasOwnProperty.call(obj, prop) ? obj[prop] : null;
    }

    return null;
  }

  function evalBlock(block, env) {
    const scope = new Env(env);
    let last = null;
    for (const stmt of block.body) {
      const val = evalNode(stmt, scope);
      if (val instanceof ReturnSignal) return val;
      last = val;
    }
    return last;
  }

  function evalNode(node, env) {
    tick();
    switch (node.type) {
      case 'Program': {
        let last = null;
        for (const stmt of node.body) {
          const val = evalNode(stmt, env);
          if (val instanceof ReturnSignal) return val.value;
          last = val;
        }
        return last;
      }
      case 'Block':
        return evalBlock(node, env);
      case 'LetDecl':
        return env.define(node.name, evalNode(node.init, env));
      case 'FnDecl':
        return env.define(node.name, { _clearFn: true, params: node.params, body: node.body, closure: env });
      case 'ReturnStmt':
        return new ReturnSignal(node.value ? evalNode(node.value, env) : null);
      case 'ExprStmt':
        return evalNode(node.expr, env);
      case 'Literal':
        return node.value;
      case 'Ident':
        return env.get(node.name);
      case 'TemplateExpr':
        return node.parts.map((p) => formatVal(evalNode(p, env))).join('');
      case 'ListExpr':
        return node.items.map((it) => evalNode(it, env));
      case 'ObjectExpr': {
        const obj = Object.create(null);
        for (const { key, value } of node.entries) {
          if (BLOCKED_PROPS.has(key)) throw new Error(`Blocked property key '${key}'`);
          obj[key] = evalNode(value, env);
        }
        return obj;
      }
      case 'LambdaExpr':
        return { _clearFn: true, params: node.params, body: node.body, closure: env };
      case 'UnaryExpr': {
        const v = evalNode(node.arg, env);
        if (node.op === '!') return !isTruthy(v);
        if (node.op === '-') return -v;
        throw new Error(`Unknown unary op '${node.op}'`);
      }
      case 'BinaryExpr': {
        if (node.op === '&&') {
          const l = evalNode(node.left, env);
          return isTruthy(l) ? evalNode(node.right, env) : l;
        }
        if (node.op === '||') {
          const l = evalNode(node.left, env);
          return isTruthy(l) ? l : evalNode(node.right, env);
        }
        if (node.op === '??') {
          const l = evalNode(node.left, env);
          return l === null || l === undefined ? evalNode(node.right, env) : l;
        }
        const l = evalNode(node.left, env);
        const r = evalNode(node.right, env);
        switch (node.op) {
          case '+': return l + r;
          case '-': return l - r;
          case '*': return l * r;
          case '/': return l / r;
          case '%': return l % r;
          case '<': return l < r;
          case '<=': return l <= r;
          case '>': return l > r;
          case '>=': return l >= r;
          case '==': return l === r; // Strict equality (SPEC.md Section 7)
          case '!=': return l !== r;
          default: throw new Error(`Unknown binary op '${node.op}'`);
        }
      }
      case 'TernaryExpr':
        return isTruthy(evalNode(node.cond, env))
          ? evalNode(node.consequent, env)
          : evalNode(node.alternate, env);
      case 'AssignExpr': {
        const rhs = evalNode(node.right, env);
        const applyOp = (cur) => {
          if (node.op === '=') return rhs;
          if (node.op === '+=') return cur + rhs;
          if (node.op === '-=') return cur - rhs;
          if (node.op === '*=') return cur * rhs;
          if (node.op === '/=') return cur / rhs;
          throw new Error(`Unknown assignment op '${node.op}'`);
        };
        if (node.left.type === 'Ident') {
          const nextVal = applyOp(node.op === '=' ? null : env.get(node.left.name));
          return env.set(node.left.name, nextVal);
        }
        if (node.left.type === 'MemberExpr') {
          const obj = evalNode(node.left.object, env);
          if (BLOCKED_PROPS.has(node.left.prop)) throw new Error(`Blocked property '${node.left.prop}'`);
          const nextVal = applyOp(node.op === '=' ? null : obj[node.left.prop]);
          obj[node.left.prop] = nextVal;
          return nextVal;
        }
        throw new SyntaxError('Invalid assignment target');
      }
      case 'MemberExpr': {
        const obj = evalNode(node.object, env);
        return getMember(obj, node.prop, node.optional);
      }
      case 'IndexExpr': {
        const obj = evalNode(node.object, env);
        const idx = evalNode(node.index, env);
        if (obj === null || obj === undefined) return null;
        if (typeof idx === 'string' && BLOCKED_PROPS.has(idx)) {
          throw new Error(`Blocked property '${idx}'`);
        }
        return obj[idx] ?? null;
      }
      case 'CallExpr': {
        const callee = evalNode(node.callee, env);
        const args = node.args.map((a) => evalNode(a, env));
        return invokeCallable(callee, args);
      }
      case 'IfStmt': {
        if (isTruthy(evalNode(node.test, env))) {
          return evalNode(node.consequent, env);
        }
        return node.alternate ? evalNode(node.alternate, env) : null;
      }
      case 'ForStmt': {
        const iter = evalNode(node.iterable, env);
        if (!Array.isArray(iter)) throw new TypeError('for ... in expects a list');
        let last = null;
        for (const el of iter) {
          tick();
          const loopEnv = new Env(env);
          loopEnv.define(node.item, el);
          const res = evalBlock(node.body, loopEnv);
          if (res instanceof ReturnSignal) return res;
          last = res;
        }
        return last;
      }
      case 'MatchExpr': {
        const subj = evalNode(node.subject, env);
        for (const arm of node.arms) {
          if (arm.pattern.type === 'Wildcard' || evalNode(arm.pattern, env) === subj) {
            return evalNode(arm.body, env);
          }
        }
        return null;
      }
      default:
        throw new Error(`Unsupported AST node '${node.type}'`);
    }
  }

  const value = evalNode(ast, root);
  return { value, output, steps };
}
