/**
 * Ways to read a submission's source during review: as submitted, reformatted
 * by clang-format, or with its C and C++ macros expanded and then formatted.
 * A program squeezed onto one line, or hidden behind `#define`s, reads like
 * any other once formatted.
 *
 * Every view keeps, for each character, the offset in the submitted source it
 * came from (`origin`), so a range of the submitted source (a matched
 * fragment, say) can be found again in the view.
 */

export type SourceView = 'original' | 'formatted' | 'expanded';

export interface ViewedSource {
  text: string;
  /**
   * For each UTF-16 unit of `text`, the offset in the submitted source it
   * came from; -1 for whitespace the view added. A character a macro
   * expansion produced points at the macro's name where it was used.
   */
  origin: Int32Array;
}

/** The submitted source itself, as a view. */
export function identityView(source: string): ViewedSource {
  const origin = new Int32Array(source.length);
  for (let i = 0; i < source.length; i++) origin[i] = i;
  return { text: source, origin };
}

type LanguageFamily = 'c' | 'cpp' | 'java' | 'javascript' | 'typescript';

/**
 * The family of a submission's language id, for the ids language plugins use
 * (`cpp`, `cpp17`, `gnu++20`, `c`, `java`, `javascript`, ...); none for a
 * language clang-format does not read.
 */
function family(language: string): LanguageFamily | null {
  const id = language.toLowerCase();
  const base = id.replace(/[\d.]+$/, '');
  if (base === 'c' || base === 'gcc' || base === 'c11' || /^c\d/.test(id)) {
    return 'c';
  }
  if (
    base.startsWith('cpp') ||
    base.startsWith('c++') ||
    base.startsWith('gnu') ||
    base.startsWith('g++') ||
    base.startsWith('clang') ||
    base === 'cc' ||
    base === 'cxx'
  ) {
    return 'cpp';
  }
  if (base === 'java') return 'java';
  if (['javascript', 'js', 'node', 'nodejs'].includes(base)) {
    return 'javascript';
  }
  if (base === 'typescript' || base === 'ts') return 'typescript';
  return null;
}

const FORMATTER_FILE: Record<LanguageFamily, string> = {
  c: 'main.c',
  cpp: 'main.cpp',
  java: 'Main.java',
  javascript: 'main.js',
  typescript: 'main.ts',
};

/** The file name clang-format reads the language from; none if it cannot. */
export function formatterFile(language: string): string | null {
  const f = family(language);
  return f ? FORMATTER_FILE[f] : null;
}

/** Whether a language has a C preprocessor whose macros can be expanded. */
export function expandsMacros(language: string): boolean {
  const f = family(language);
  return f === 'c' || f === 'cpp';
}

/** The views a language offers, the submitted source first. */
export function sourceViews(language: string): SourceView[] {
  const views: SourceView[] = ['original'];
  if (formatterFile(language)) views.push('formatted');
  if (expandsMacros(language)) views.push('expanded');
  return views;
}

/**
 * One style for every program, so two programs read alike whatever their
 * authors' habits. Nothing that moves or adds code is on: includes and using
 * declarations stay where they are, no braces or namespace comments are
 * added and comments are not rewrapped, so the view changes only whitespace
 * (and the backslashes that continue a long macro) and every character can
 * be traced back to the submitted source.
 */
export const REVIEW_STYLE = `{
  BasedOnStyle: LLVM,
  IndentWidth: 4,
  ColumnLimit: 100,
  SortIncludes: Never,
  SortUsingDeclarations: Never,
  FixNamespaceComments: false,
  ReflowComments: false,
  InsertBraces: false,
  RemoveBracesLLVM: false,
  RemoveParentheses: Leave,
  RemoveSemicolon: false,
  InsertNewlineAtEOF: false,
  QualifierAlignment: Leave,
  JavaScriptQuotes: Leave,
  AllowShortBlocksOnASingleLine: Never,
  AllowShortIfStatementsOnASingleLine: Never,
  AllowShortLoopsOnASingleLine: false,
  AllowShortFunctionsOnASingleLine: None,
  AllowShortCaseLabelsOnASingleLine: false,
  MaxEmptyLinesToKeep: 1
}`;

/** Whitespace, or a backslash that continues the line. */
function skippable(text: string, i: number): number {
  const c = text.charCodeAt(i);
  // space, tab, LF, VT, FF, CR
  if (c === 32 || (c >= 9 && c <= 13)) return 1;
  if (c === 92) {
    let j = i + 1;
    while (text[j] === ' ' || text[j] === '\t') j++;
    if (text[j] === '\r' && text[j + 1] === '\n') return j + 2 - i;
    if (text[j] === '\n') return j + 1 - i;
  }
  return 0;
}

/**
 * Carries a view's origins over to its formatted text. Formatting changes
 * only whitespace and line continuations, so the two texts hold the same
 * other characters in the same order; the k-th of them in `formatted` came
 * from the k-th in `input`. Answers null if they do not match, so a caller
 * never highlights the wrong code.
 */
export function alignFormatted(
  input: ViewedSource,
  formatted: string,
): ViewedSource | null {
  const origin = new Int32Array(formatted.length).fill(-1);
  const { text } = input;
  let i = 0;
  let j = 0;
  for (;;) {
    let skip: number;
    while (i < text.length && (skip = skippable(text, i)) > 0) i += skip;
    while (j < formatted.length && (skip = skippable(formatted, j)) > 0) {
      j += skip;
    }
    if (i >= text.length || j >= formatted.length) break;
    if (text[i] !== formatted[j]) return null;
    origin[j] = input.origin[i];
    i++;
    j++;
  }
  if (i < text.length || j < formatted.length) return null;
  return { text: formatted, origin };
}

/**
 * The one-based, inclusive lines of `view` that show any of the submitted
 * source's characters `from..=to`; null if none do.
 */
export function viewLines(
  view: ViewedSource,
  from: number,
  to: number,
): [number, number] | null {
  let line = 1;
  let first = 0;
  let last = 0;
  const { text, origin } = view;
  for (let i = 0; i < text.length; i++) {
    const o = origin[i];
    if (o >= from && o <= to) {
      if (first === 0) first = line;
      last = line;
    }
    if (text.charCodeAt(i) === 10) line++;
  }
  return first === 0 ? null : [first, last];
}

// ---------------------------------------------------------------------------
// Macro expansion

/** Expansion stops past this many tokens: a macro bomb cannot hang a tab. */
const MAX_TOKENS = 200_000;

export class ExpansionTooLarge extends Error {
  constructor() {
    super('macro expansion too large');
    this.name = 'ExpansionTooLarge';
  }
}

type Kind = 'id' | 'num' | 'str' | 'punct' | 'other';

interface Tok {
  kind: Kind;
  text: string;
  /** Offset of the first character in the spliced source, or -1. */
  at: number;
  /** Whether `text` is the spliced source at `at`, character for character. */
  verbatim: boolean;
  /** The whitespace and comments before it, as a spliced range. */
  gap: [number, number] | null;
  /** Macros this token came out of, which it must not expand again. */
  hide: ReadonlySet<string> | null;
  /** The offset of the macro use it came from, for a token with no `at`. */
  site: number;
}

interface Directive {
  kind: 'directive';
  gap: [number, number] | null;
  /** The spliced range of the line, from its `#` up to its newline. */
  range: [number, number];
  name: string;
  tokens: Tok[];
}

type Item = Tok | Directive;

interface Macro {
  /** Null for an object-like macro. */
  params: string[] | null;
  variadic: boolean;
  body: Tok[];
}

const PUNCTUATORS = [
  '%:%:',
  '...',
  '<<=',
  '>>=',
  '->*',
  '<=>',
  '##',
  '%:',
  '::',
  '->',
  '++',
  '--',
  '<<',
  '>>',
  '<=',
  '>=',
  '==',
  '!=',
  '&&',
  '||',
  '+=',
  '-=',
  '*=',
  '/=',
  '%=',
  '&=',
  '|=',
  '^=',
  '.*',
];

const STRING_PREFIX = /^(?:u8|u|U|L)?R?$/;

/** The source with its backslash-newlines removed, and where each unit came from. */
function splice(source: string): { text: string; from: Int32Array } {
  const out: string[] = [];
  const from: number[] = [];
  for (let i = 0; i < source.length; i++) {
    if (source[i] === '\\') {
      let j = i + 1;
      if (source[j] === '\r') j++;
      if (source[j] === '\n') {
        i = j;
        continue;
      }
    }
    out.push(source[i]);
    from.push(i);
  }
  return { text: out.join(''), from: Int32Array.from(from) };
}

const ID_START = /[\p{L}_$]/u;
const ID_PART = /[\p{L}\p{N}_$]/u;

/** Tokens and directives of a spliced source, whitespace and comments kept as gaps. */
function lex(text: string): Item[] {
  const items: Item[] = [];
  let i = 0;
  let gapStart = 0;
  let lineStart = true;
  let directive: Directive | null = null;

  const gap = (): [number, number] | null =>
    i > gapStart ? [gapStart, i] : null;

  const push = (kind: Kind, end: number) => {
    const tok: Tok = {
      kind,
      text: text.slice(i, end),
      at: i,
      verbatim: true,
      gap: directive ? null : gap(),
      hide: null,
      site: i,
    };
    if (directive) directive.tokens.push(tok);
    else items.push(tok);
    i = end;
    gapStart = i;
    lineStart = false;
  };

  while (i < text.length) {
    const c = text[i];
    if (c === '\n') {
      if (directive) {
        directive.range[1] = i;
        directive = null;
        gapStart = i;
      }
      i++;
      lineStart = true;
      continue;
    }
    if (c === ' ' || c === '\t' || c === '\r' || c === '\f' || c === '\v') {
      i++;
      continue;
    }
    if (c === '/' && text[i + 1] === '/') {
      while (i < text.length && text[i] !== '\n') i++;
      continue;
    }
    if (c === '/' && text[i + 1] === '*') {
      const end = text.indexOf('*/', i + 2);
      i = end < 0 ? text.length : end + 2;
      continue;
    }
    if (lineStart && !directive && (c === '#' || text.startsWith('%:', i))) {
      directive = {
        kind: 'directive',
        gap: gap(),
        range: [i, text.length],
        name: '',
        tokens: [],
      };
      items.push(directive);
      i += c === '#' ? 1 : 2;
      gapStart = i;
      lineStart = false;
      continue;
    }
    if (ID_START.test(c)) {
      let end = i + 1;
      while (end < text.length && ID_PART.test(text[end])) end++;
      const word = text.slice(i, end);
      const quote = text[end];
      if ((quote === '"' || quote === "'") && STRING_PREFIX.test(word)) {
        push('str', literalEnd(text, end, word.endsWith('R')));
      } else {
        if (
          directive &&
          directive.name === '' &&
          directive.tokens.length === 0
        ) {
          directive.name = word;
        }
        push('id', end);
      }
      continue;
    }
    if (/[0-9]/.test(c) || (c === '.' && /[0-9]/.test(text[i + 1] ?? ''))) {
      let end = i + 1;
      while (end < text.length) {
        const d = text[end];
        if (
          /[eEpP]/.test(d) &&
          (text[end + 1] === '+' || text[end + 1] === '-')
        ) {
          end += 2;
        } else if (/[0-9A-Za-z_.']/.test(d)) {
          end++;
        } else break;
      }
      push('num', end);
      continue;
    }
    if (c === '"' || c === "'") {
      push('str', literalEnd(text, i, false));
      continue;
    }
    const punct = PUNCTUATORS.find((p) => text.startsWith(p, i));
    push(
      punct || /[!-~]/.test(c) ? 'punct' : 'other',
      i + (punct?.length ?? 1),
    );
  }
  if (directive) directive.range[1] = text.length;
  // A directive's name is its first token.
  for (const item of items) {
    if (item.kind === 'directive') {
      item.name = item.tokens[0]?.kind === 'id' ? item.tokens[0].text : '';
    }
  }
  return items;
}

/** Where a string or character literal opening at `quote` ends. */
function literalEnd(text: string, quote: number, raw: boolean): number {
  const q = text[quote];
  if (raw && q === '"') {
    const open = text.indexOf('(', quote);
    if (open > quote && open - quote <= 17) {
      const close = `)${text.slice(quote + 1, open)}"`;
      const end = text.indexOf(close, open);
      if (end >= 0) return end + close.length;
    }
  }
  let i = quote + 1;
  while (i < text.length && text[i] !== q && text[i] !== '\n') {
    i += text[i] === '\\' ? 2 : 1;
  }
  return Math.min(text.length, i + 1);
}

function synthetic(text: string, kind: Kind, from: Tok): Tok {
  return {
    kind,
    text,
    at: -1,
    verbatim: false,
    gap: null,
    hide: null,
    site: from.at >= 0 ? from.at : from.site,
  };
}

function isPunct(tok: Tok | undefined, text: string): boolean {
  return tok?.kind === 'punct' && tok.text === text;
}

function defineMacro(macros: Map<string, Macro>, d: Directive) {
  const [, name, ...rest] = d.tokens;
  if (name?.kind !== 'id') return;
  let body = rest;
  let params: string[] | null = null;
  let variadic = false;
  const open = rest[0];
  // A function-like macro's `(` touches its name.
  if (isPunct(open, '(') && open.at === name.at + name.text.length) {
    params = [];
    let i = 1;
    for (; i < rest.length && !isPunct(rest[i], ')'); i++) {
      const tok = rest[i];
      if (isPunct(tok, '...')) {
        variadic = true;
        params.push('__VA_ARGS__');
      } else if (tok.kind === 'id') {
        if (isPunct(rest[i + 1], '...')) {
          variadic = true;
          i++;
        }
        params.push(tok.text);
      }
    }
    body = rest.slice(i + 1);
  }
  macros.set(name.text, { params, variadic, body });
}

class Expander {
  private emitted = 0;
  private readonly macros: Map<string, Macro>;

  constructor(macros: Map<string, Macro>) {
    this.macros = macros;
  }

  private count(n: number) {
    this.emitted += n;
    if (this.emitted > MAX_TOKENS) throw new ExpansionTooLarge();
  }

  /**
   * Expands `items`, whose directives take effect in order. The input is a
   * stack, last item on top, so an expansion is pushed back and rescanned.
   */
  run(items: Item[], onDirective?: (d: Directive) => void): Tok[] {
    const stack = [...items].reverse();
    const out: Tok[] = [];
    while (stack.length > 0) {
      const item = stack.pop()!;
      if (item.kind === 'directive') {
        onDirective?.(item);
        continue;
      }
      const macro = item.kind === 'id' ? this.macros.get(item.text) : undefined;
      if (!macro || item.hide?.has(item.text)) {
        out.push(item);
        continue;
      }
      let args: Tok[][] | null = null;
      if (macro.params) {
        args = this.collectArgs(stack, macro);
        if (!args) {
          out.push(item);
          continue;
        }
      }
      const body = this.substitute(macro, args, item);
      this.count(body.length);
      for (let k = body.length - 1; k >= 0; k--) stack.push(body[k]);
    }
    return out;
  }

  /** The arguments of a call whose `(` is on top of `stack`; null if none. */
  private collectArgs(stack: Item[], macro: Macro): Tok[][] | null {
    const top = stack[stack.length - 1];
    if (!top || top.kind === 'directive' || !isPunct(top, '(')) return null;
    const taken: Item[] = [stack.pop()!];
    const args: Tok[][] = [[]];
    const params = macro.params ?? [];
    let depth = 1;
    while (stack.length > 0) {
      const tok = stack.pop()!;
      taken.push(tok);
      if (tok.kind === 'directive') break;
      if (isPunct(tok, '(')) depth++;
      else if (isPunct(tok, ')')) {
        depth--;
        if (depth === 0) {
          return args.length === 1 &&
            args[0].length === 0 &&
            params.length === 0
            ? []
            : args;
        }
      } else if (
        isPunct(tok, ',') &&
        depth === 1 &&
        !(macro.variadic && args.length >= params.length)
      ) {
        args.push([]);
        continue;
      }
      args[args.length - 1].push(tok);
    }
    // Unbalanced: put everything back and leave the name as it is.
    for (let k = taken.length - 1; k >= 0; k--) stack.push(taken[k]);
    return null;
  }

  private substitute(macro: Macro, args: Tok[][] | null, call: Tok): Tok[] {
    const hide = new Set(call.hide ?? []);
    hide.add(call.text);
    const params = macro.params ?? [];
    const argOf = (tok: Tok | undefined): Tok[] | null => {
      if (!args || tok?.kind !== 'id') return null;
      const k = params.indexOf(tok.text);
      return k < 0 ? null : (args[k] ?? []);
    };
    const expanded = new Map<number, Tok[]>();
    const expandedArg = (k: number): Tok[] => {
      let done = expanded.get(k);
      if (!done) {
        done = this.run(args?.[k] ?? []);
        expanded.set(k, done);
      }
      return done;
    };

    const out: Tok[] = [];
    const body = macro.body;
    for (let i = 0; i < body.length; i++) {
      const tok = body[i];
      // `#param`: the argument's spelling, as a string literal.
      if (args && isPunct(tok, '#') && argOf(body[i + 1])) {
        const text = argOf(body[i + 1])!
          .map((t) => t.text)
          .join(' ')
          .replace(/\\/g, '\\\\')
          .replace(/"/g, '\\"');
        out.push(synthetic(`"${text}"`, 'str', call));
        i++;
        continue;
      }
      // `a ## b`: glue the last token so far to the next operand's first.
      if (isPunct(tok, '##') && out.length > 0 && i + 1 < body.length) {
        const next = body[i + 1];
        const operand = argOf(next) ?? [next];
        const left = out.pop()!;
        const [first, ...restOf] = operand;
        const glued = first ? left.text + first.text : left.text;
        out.push(...retokenize(glued, call));
        out.push(...restOf.map((t) => fromBody(t, call)));
        i++;
        continue;
      }
      const raw = argOf(tok);
      if (raw) {
        const pasted = isPunct(body[i + 1], '##') || isPunct(body[i - 1], '##');
        const k = params.indexOf(tok.text);
        out.push(...(pasted ? raw : expandedArg(k)));
        continue;
      }
      out.push(fromBody(tok, call));
    }
    for (const tok of out) {
      const merged = new Set(tok.hide ?? []);
      hide.forEach((name) => merged.add(name));
      tok.hide = merged;
    }
    if (out[0]) out[0] = { ...out[0], gap: call.gap };
    return out;
  }
}

/** A token of a macro's body, placed at the macro's use. */
function fromBody(tok: Tok, call: Tok): Tok {
  return { ...synthetic(tok.text, tok.kind, call), hide: tok.hide };
}

/** The tokens of text two pasted tokens make. */
function retokenize(text: string, call: Tok): Tok[] {
  return lex(text)
    .filter((item): item is Tok => item.kind !== 'directive')
    .map((t) => synthetic(t.text, t.kind, call));
}

/**
 * The source with its object-like and function-like macros expanded, the
 * way the C preprocessor does: arguments are expanded before they replace
 * their parameters, `#` makes a string and `##` pastes tokens, and a macro
 * never expands inside its own expansion. `#define` and `#undef` lines are
 * consumed; every other directive (`#include`, `#if`, ...) stays as written,
 * and conditional code is kept on both sides of an `#if`, since a reviewer
 * wants to see all of it.
 */
export function expandMacros(source: string): ViewedSource {
  const spliced = splice(source);
  const macros = new Map<string, Macro>();
  const expander = new Expander(macros);

  const parts: string[] = [];
  const origins: number[] = [];
  let atLineStart = true;
  let needNewline = false;

  const write = (text: string, origin: (k: number) => number) => {
    for (let k = 0; k < text.length; k++) {
      parts.push(text[k]);
      origins.push(origin(k));
    }
    if (text.length > 0) atLineStart = text.endsWith('\n');
  };
  const writeRange = ([from, to]: [number, number]) =>
    write(spliced.text.slice(from, to), (k) => spliced.from[from + k]);
  /** Where the last token written from the source ends, to keep its neighbour touching. */
  let lastEnd = -1;
  const writeGap = (
    gap: [number, number] | null,
    first: boolean,
    touching = false,
  ) => {
    const text = gap ? spliced.text.slice(gap[0], gap[1]) : '';
    if (needNewline && !text.includes('\n')) write('\n', () => -1);
    needNewline = false;
    if (gap) writeRange(gap);
    else if (!first && !atLineStart && !touching) write(' ', () => -1);
  };

  const emit = (tok: Tok, first: boolean) => {
    writeGap(tok.gap, first, tok.verbatim && tok.at === lastEnd);
    if (tok.verbatim) {
      writeRange([tok.at, tok.at + tok.text.length]);
      lastEnd = tok.at + tok.text.length;
    } else {
      write(tok.text, () => spliced.from[tok.site] ?? -1);
      lastEnd = -1;
    }
  };

  let first = true;
  const flush = (toks: Tok[]) => {
    for (const tok of toks) {
      emit(tok, first);
      first = false;
    }
  };

  // Expand the source a stretch at a time, between directives, so each
  // `#define` takes effect where it stands.
  const items = lex(spliced.text);
  let pending: Item[] = [];
  const drain = () => {
    if (pending.length > 0) flush(expander.run(pending));
    pending = [];
  };
  for (let k = 0; k < items.length; k++) {
    const item = items[k];
    if (item.kind !== 'directive') {
      pending.push(item);
      continue;
    }
    // A call's arguments may run past a directive only in odd code; the
    // stretch ends at the directive either way.
    drain();
    if (item.name === 'define') {
      defineMacro(macros, item);
      continue;
    }
    if (item.name === 'undef') {
      const name = item.tokens[1];
      if (name?.kind === 'id') macros.delete(name.text);
      continue;
    }
    writeGap(item.gap, first);
    if (!atLineStart) write('\n', () => -1);
    writeRange(item.range);
    lastEnd = -1;
    needNewline = true;
    first = false;
  }
  drain();
  if (needNewline || !atLineStart) write('\n', () => -1);

  return { text: parts.join(''), origin: Int32Array.from(origins) };
}
