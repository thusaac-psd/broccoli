/** What a judge has typed for an answer, and how it will be sent. */
export interface AnswerDraft {
  content: string;
  publish: boolean;
  resolve: boolean;
}

/** A fresh answer: private, and closing the question. */
export const EMPTY_DRAFT: AnswerDraft = {
  content: '',
  publish: false,
  resolve: true,
};
