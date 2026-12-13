/** Monaco's language id for a submission language id. */
export const LANG_TO_MONACO: Record<string, string> = {
  cpp: 'cpp',
  c: 'c',
  python3: 'python',
  java: 'java',
  rust: 'rust',
  go: 'go',
  javascript: 'javascript',
  typescript: 'typescript',
};

/** A short label for a submission language id. */
export const LANG_DISPLAY: Record<string, string> = {
  cpp: 'C++',
  c: 'C',
  python3: 'Python',
  java: 'Java',
  rust: 'Rust',
  go: 'Go',
  javascript: 'JS',
  typescript: 'TS',
};

/** Monaco's language for a submission language, plain text when unknown. */
export function monacoLanguage(language: string | undefined): string {
  return language ? (LANG_TO_MONACO[language] ?? language) : 'plaintext';
}
