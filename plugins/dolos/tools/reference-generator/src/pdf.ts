// A PDF's text, line by line, password-protected PDFs included.

import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { getDocument } from 'pdfjs-dist/legacy/build/pdf.mjs';

/** pdfjs's own data: the character maps CJK fonts need, and the base fonts. */
function pdfjsData(dir: string): string {
  const root = dirname(
    fileURLToPath(import.meta.resolve('pdfjs-dist/package.json')),
  );
  return `${join(root, dir)}/`;
}

/** Every line of the PDF's text, in page order. */
export async function pdfLines(
  path: string,
  password?: string,
): Promise<string[]> {
  const task = getDocument({
    data: new Uint8Array(readFileSync(path)),
    password,
    cMapUrl: pdfjsData('cmaps'),
    cMapPacked: true,
    standardFontDataUrl: pdfjsData('standard_fonts'),
    useSystemFonts: false,
    verbosity: 0,
  });
  let pdf;
  try {
    pdf = await task.promise;
  } catch (error) {
    if (error instanceof Error && error.name === 'PasswordException') {
      throw new Error(
        password
          ? `the password for ${path} is wrong`
          : `${path} needs a password: pass --pdf-password`,
      );
    }
    throw error;
  }
  const lines: string[] = [];
  for (let n = 1; n <= pdf.numPages; n++) {
    const page = await pdf.getPage(n);
    const content = await page.getTextContent();
    let line = '';
    for (const item of content.items) {
      if (!('str' in item)) continue;
      line += item.str;
      if (item.hasEOL) {
        lines.push(line);
        line = '';
      }
    }
    if (line) lines.push(line);
    page.cleanup();
  }
  await task.destroy();
  return lines.map((l) => l.replace(/\s+$/, ''));
}
