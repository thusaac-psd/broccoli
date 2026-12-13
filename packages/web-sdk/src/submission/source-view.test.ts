import assert from 'node:assert/strict';
import { describe, it } from 'node:test';

import {
  alignFormatted,
  expandMacros,
  ExpansionTooLarge,
  formatterFile,
  identityView,
  sourceViews,
  viewLines,
} from './source-view.ts';

/** The expanded text with whitespace runs collapsed, for comparison. */
function squash(text: string): string {
  return text.replace(/\s+/g, ' ').trim();
}

describe('expandMacros', () => {
  it('expands object-like and function-like macros and drops their definitions', () => {
    const source = [
      '#include <cstdio>',
      '#define int long long',
      '#define F(i,a,b) for(int i=(a);i<(b);++i)',
      'signed main(){int n=3;F(i,0,n)printf("%d",i);}',
    ].join('\n');
    const view = expandMacros(source);
    assert.equal(
      squash(view.text),
      '#include <cstdio> signed main(){ long long n=3; for ( long long i = ( 0 ) ; i < ( n ) ; ++ i ) printf("%d",i);}',
    );
    assert.ok(view.text.startsWith('#include <cstdio>\n'));
    assert.equal(view.origin.length, view.text.length);
  });

  it('keeps argument tokens pointing at where they were written', () => {
    const source = '#define SQ(x) ((x)*(x))\nint y=SQ(abc);';
    const view = expandMacros(source);
    const at = view.text.indexOf('abc');
    assert.equal(view.origin[at], source.indexOf('abc'));
    // Body tokens point at the macro's use.
    const star = view.text.indexOf('*');
    assert.equal(view.origin[star], source.indexOf('SQ(abc)'));
  });

  it('stringizes, pastes and stops a macro expanding inside itself', () => {
    const source = [
      '#define S(x) #x',
      '#define CAT(a,b) a##b',
      '#define self self+1',
      'const char*s=S(a "b");int CAT(fo,o)=self;',
    ].join('\n');
    assert.equal(
      squash(expandMacros(source).text),
      'const char*s= "a \\"b\\"" ;int foo = self + 1 ;',
    );
  });

  it('expands macros passed as arguments and macros that name others', () => {
    const source = [
      '#define rep(i,n) for(int i=0;i<n;i++)',
      '#define LOOP rep',
      '#define N 10',
      'LOOP(i,N)x++;',
    ].join('\n');
    assert.equal(
      squash(expandMacros(source).text),
      'for ( int i = 0 ; i < 10 ; i ++ ) x++;',
    );
  });

  it('handles variadic macros and undef', () => {
    const source = [
      '#define P(fmt, ...) printf(fmt, __VA_ARGS__)',
      'P("%d %d", a, b);',
      '#undef P',
      'P(1);',
    ].join('\n');
    assert.equal(
      squash(expandMacros(source).text),
      'printf ( "%d %d" , a, b ) ; P(1);',
    );
  });

  it('leaves a function-like macro without arguments alone', () => {
    assert.equal(
      squash(expandMacros('#define f(x) x\nint f = 1;').text),
      'int f = 1;',
    );
  });

  it('joins continued definitions and leaves strings and comments alone', () => {
    const source = [
      '#define LONG a + \\',
      '  b',
      '// LONG in a comment',
      'x = LONG; y = "LONG";',
    ].join('\n');
    assert.equal(
      squash(expandMacros(source).text),
      '// LONG in a comment x = a + b ; y = "LONG";',
    );
  });

  it('refuses an expansion that explodes', () => {
    const lines = ['#define A0 x x'];
    for (let i = 1; i < 30; i++)
      lines.push(`#define A${i} A${i - 1} A${i - 1}`);
    lines.push('A29');
    assert.throws(() => expandMacros(lines.join('\n')), ExpansionTooLarge);
  });
});

describe('alignFormatted', () => {
  it('maps every character of the formatted text back to the source', () => {
    const source = 'int main(){return 0;}';
    const formatted = 'int main() {\n    return 0;\n}\n';
    const view = alignFormatted(identityView(source), formatted);
    assert.ok(view);
    const r = formatted.indexOf('return');
    assert.equal(view.origin[r], source.indexOf('return'));
    assert.equal(view.origin[formatted.indexOf('\n')], -1);
  });

  it('ignores line continuations the formatter adds', () => {
    const source = '#define F(x) x+1';
    const formatted = '#define F(x) \\\n    x + 1';
    assert.ok(alignFormatted(identityView(source), formatted));
  });

  it('answers null when the formatter changed code', () => {
    assert.equal(alignFormatted(identityView('a;b;'), 'b;a;'), null);
  });
});

describe('viewLines', () => {
  it('finds the lines that show a range of the source', () => {
    const source = 'int a;int b;int c;';
    const view = alignFormatted(identityView(source), 'int a;\nint b;\nint c;');
    assert.ok(view);
    const from = source.indexOf('int b');
    assert.deepEqual(viewLines(view, from, source.indexOf('c')), [2, 3]);
    assert.deepEqual(viewLines(identityView(source), 0, 3), [1, 1]);
    assert.equal(viewLines(view, 100, 200), null);
  });
});

describe('languages', () => {
  it('offers formatting to the C family, Java and JavaScript only', () => {
    assert.equal(formatterFile('cpp17'), 'main.cpp');
    assert.equal(formatterFile('gnu++20'), 'main.cpp');
    assert.equal(formatterFile('c'), 'main.c');
    assert.equal(formatterFile('java'), 'Main.java');
    assert.equal(formatterFile('python3'), null);
    assert.deepEqual(sourceViews('cpp'), ['original', 'formatted', 'expanded']);
    assert.deepEqual(sourceViews('java'), ['original', 'formatted']);
    assert.deepEqual(sourceViews('rust'), ['original']);
  });
});
