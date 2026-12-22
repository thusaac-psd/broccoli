/**
 * How well what someone types matches a record's names. Matching is by word
 * order-free terms: every term must be found in some name of the record, so
 * `qualifier b` finds problem B of the qualifier.
 *
 * A name is found by its text, without regard to case, width, accents,
 * spaces or punctuation (`lab1 a7` finds seat A7 in Lab 1, `A07` finds A7);
 * by its words' initials; and, for Chinese, by pinyin: whole, by initials,
 * or any mix of the two (`qinghua`, `qh` and `qhua` all find 清华).
 */

/** The toneless pinyin readings of a Chinese character; none for another. */
export type Readings = (char: string) => readonly string[];

export interface Name {
  /** As compared: folded, with single spaces between words. */
  text: string;
  /** `text` without its spaces. */
  joined: string;
  words: string[];
  /** The first letter of each word, when there are at least two. */
  initials: string;
  /** Per character of `joined`, its readings; null when none has any. */
  readings: (readonly string[] | null)[] | null;
  /** The whole name in pinyin, to forgive slips in. */
  spelled: string;
  /** Running text, found by what it says and never by a near miss. */
  prose: boolean;
}

const MARKS = /\p{M}+/gu;
const NOT_WORD = /[^\p{L}\p{N}#+]+/gu;
const HAN = /\p{Script=Han}/u;

/** `text` with everything that is typed differently by habit made equal. */
export function fold(text: string): string {
  return (
    text
      .normalize('NFKD')
      .replace(MARKS, '')
      .toLowerCase()
      .replace(NOT_WORD, ' ')
      // Seat A07 is seat A7.
      .replace(/(^|[^\d])0+(?=\d)/g, '$1')
      .trim()
  );
}

/** Readings as people type them: `zh` may be `z`, `ng` may be `n`, ü is v. */
function typedAs(reading: string): string[] {
  const plain = reading.replace(/ü/g, 'v');
  const typed = new Set([plain, plain.replace(/v/g, 'u')]);
  for (const r of [...typed]) typed.add(r.replace(/^([zcs])h/, '$1'));
  for (const r of [...typed]) typed.add(r.replace(/ng$/, 'n'));
  return [...typed];
}

export function nameOf(raw: string, readingsOf: Readings): Name {
  const text = fold(raw);
  const words = text.split(' ').filter(Boolean);
  const joined = words.join('');
  const readings = HAN.test(joined)
    ? [...joined].map((c) => {
        const found = HAN.test(c) ? readingsOf(c) : [];
        return found.length > 0 ? found.flatMap(typedAs) : null;
      })
    : null;
  return {
    text,
    joined,
    words,
    initials: words.length > 1 ? words.map((w) => w[0]).join('') : '',
    readings,
    spelled: readings
      ? [...joined].map((c, i) => readings[i]?.[0] ?? c).join('')
      : '',
    prose: false,
  };
}

/** Running text, such as a question: long enough to hold most letters. */
export function proseOf(raw: string): Name {
  return { ...nameOf(raw, () => []), prose: true };
}

/**
 * Whether `term` spells `name` from character `at` on, each Chinese
 * character by any beginning of a reading and each other character by
 * itself. Answers how many characters it spells, 0 for none.
 */
function spells(name: Name, chars: string[], term: string, at: number): number {
  if (term === '') return 0;
  if (at >= chars.length) return -1;
  const readings = name.readings?.[at];
  const forms = readings ?? [chars[at]];
  for (const form of forms) {
    let shared = 0;
    while (shared < form.length && form[shared] === term[shared]) shared++;
    const least = readings ? 1 : form.length;
    // The longest beginning first: `xian` is 先 before it is 西安's start.
    for (let n = shared; n >= least; n--) {
      const rest = spells(name, chars, term.slice(n), at + 1);
      if (rest >= 0) return rest + 1;
    }
  }
  return -1;
}

/** Best first. A near miss is what `NEAR` and below stand for. */
const EXACT = 100;
const START = 90;
const WORD_START = 80;
const INSIDE = 70;
const PINYIN_ALL = 85;
const PINYIN_START = 75;
const PINYIN_INSIDE = 60;
const INITIALS = 65;
export const NEAR = 40;
const LOOSE = 20;

function pinyinScore(name: Name, term: string): number {
  if (!name.readings || !/^[a-z0-9]+$/.test(term)) return 0;
  const chars = [...name.joined];
  for (let at = 0; at < chars.length; at++) {
    const spelled = spells(name, chars, term, at);
    if (spelled <= 0) continue;
    // One letter is a beginning of too many characters to find one inside.
    if (at === 0) return spelled === chars.length ? PINYIN_ALL : PINYIN_START;
    if (term.length > 1) return PINYIN_INSIDE;
  }
  return 0;
}

/**
 * How many slips (a letter added, dropped, changed, or two swapped) turn
 * `a` into `b`, or into `b`'s beginning; more than `most` reads `most + 1`.
 */
export function slips(a: string, b: string, most: number): number {
  let before: number[] = [];
  let last = Array.from({ length: b.length + 1 }, (_, j) => j);
  for (let i = 1; i <= a.length; i++) {
    const row = [i];
    for (let j = 1; j <= b.length; j++) {
      const same = a[i - 1] === b[j - 1];
      let cost = Math.min(
        last[j] + 1,
        row[j - 1] + 1,
        last[j - 1] + (same ? 0 : 1),
      );
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) {
        cost = Math.min(cost, before[j - 2] + 1);
      }
      row.push(cost);
    }
    if (Math.min(...row) > most) return most + 1;
    before = last;
    last = row;
  }
  return Math.min(...last);
}

/** The slips forgiven in a term: none in a short one or in a number. */
function forgiven(term: string): number {
  if (term.length < 4 || /^[a-z]{0,2}\d+$/.test(term)) return 0;
  return term.length < 8 ? 1 : 2;
}

const numbers = (text: string) => text.match(/\d+/g) ?? [];

/**
 * Whether each number in `term` begins one in `word`: a slip never makes
 * team 23 out of team 21.
 */
function numbersAgree(term: string, word: string): boolean {
  const have = numbers(word);
  return numbers(term).every((n) => have.some((h) => h.startsWith(n)));
}

/** Whether `term`'s letters all stand in `text`, in order, from its start. */
function threads(term: string, text: string): boolean {
  if (term.length < 3 || term[0] !== text[0]) return false;
  let at = 0;
  for (const char of term) {
    at = text.indexOf(char, at) + 1;
    if (at === 0) return false;
  }
  return true;
}

function nearScore(name: Name, term: string): number {
  const most = forgiven(term);
  if (most > 0) {
    let least = most + 1;
    for (const word of [...name.words, name.joined, name.spelled]) {
      if (word.length + most < term.length || !numbersAgree(term, word)) {
        continue;
      }
      const part = word.slice(0, term.length + most);
      least = Math.min(least, slips(term, part, most));
      if (least === 1) break;
    }
    if (least <= most) return NEAR - 5 * (least - 1);
  }
  return name.words.some((word) => threads(term, word)) ? LOOSE : 0;
}

function termScore(name: Name, term: string, near: boolean): number {
  if (name.text === '') return 0;
  if (name.joined === term) return EXACT;
  if (name.joined.startsWith(term)) return START;
  if (name.words.some((w) => w.startsWith(term))) return WORD_START;
  if (name.joined.includes(term)) {
    // One letter or digit stands inside almost every name.
    return term.length > 1 || HAN.test(term) ? INSIDE : 0;
  }
  if (name.prose) return 0;
  const byPinyin = pinyinScore(name, term);
  if (byPinyin > 0) return byPinyin;
  if (term.length > 1 && name.initials.startsWith(term)) return INITIALS;
  return near ? nearScore(name, term) : 0;
}

export interface Query {
  /** The folded terms, each to be found in some name. */
  terms: string[];
  /** All of them as one, for a name typed with other spaces than it has. */
  joined: string;
}

export function queryOf(text: string): Query {
  const terms = fold(text).split(' ').filter(Boolean);
  return { terms, joined: terms.join('') };
}

/**
 * How well `query` matches a record called `names`, 0 for not at all. With
 * `near`, a typo or missing letters still match, always below `NEAR + 1`.
 */
export function score(
  names: readonly Name[],
  query: Query,
  near: boolean,
): number {
  if (query.terms.length === 0) return 0;
  const best = (term: string, nearly: boolean) =>
    names.reduce((top, n) => Math.max(top, termScore(n, term, nearly)), 0);
  if (query.terms.length === 1) return best(query.joined, near);
  // Terms run together forgive no slip, or a whole term could be one.
  const whole = best(query.joined, false);
  let least = EXACT;
  let sum = 0;
  for (const term of query.terms) {
    const found = best(term, near);
    if (found === 0) return whole;
    least = Math.min(least, found);
    sum += found;
  }
  const each = sum / query.terms.length;
  return Math.max(whole, least <= NEAR ? Math.min(each, NEAR) : each);
}

export interface Searchable {
  names: readonly Name[];
}

/**
 * The records `text` finds in each list, best first and otherwise in the
 * list's own order. Near misses are given only when nothing in any list
 * matches as typed, so they never bury what was meant.
 */
export function find<T extends Searchable>(
  lists: readonly (readonly T[])[],
  text: string,
): { record: T; score: number }[][] {
  const query = queryOf(text);
  const pass = (near: boolean) =>
    lists.map((list) =>
      list
        .map((record) => ({ record, score: score(record.names, query, near) }))
        .filter((r) => r.score > 0)
        .sort((a, b) => b.score - a.score),
    );
  const asTyped = pass(false);
  return asTyped.some((found) => found.length > 0) ? asTyped : pass(true);
}
