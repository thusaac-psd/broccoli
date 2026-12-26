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

type Drafts = Record<number, AnswerDraft>;

const stores = new Map<
  string,
  { read: () => Drafts; write: (d: Drafts) => void }
>();

/**
 * The answers judge `viewerId` has begun in contest `contestId`, by thread,
 * kept until the tab closes or reloads.
 */
export function keptDrafts(contestId: number, viewerId: number) {
  const key = `${contestId}:${viewerId}`;
  let store = stores.get(key);
  if (!store) {
    let drafts: Drafts = {};
    store = {
      read: () => drafts,
      write: (next) => {
        drafts = next;
      },
    };
    stores.set(key, store);
  }
  return store;
}
