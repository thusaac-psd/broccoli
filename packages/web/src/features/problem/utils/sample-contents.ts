import type { StoredText } from '@broccoli/web-sdk/problem';

/**
 * Each sample's input and output shown inline, by test case id. A part left
 * out is offered as a download instead; a part without text (binary, or
 * missing from storage) says why.
 */
export type SampleContentMap = Record<number, SampleContent>;

export interface SampleContent {
  input?: StoredText;
  output?: StoredText;
}
