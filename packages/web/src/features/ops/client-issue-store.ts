import { ClientIssueTracker } from './client-issues';

/**
 * The browser's one tracker. Code outside React (the error reporter, the
 * chunk-reload recovery) notes what it sees here; `ClientIssueWatcher` sends
 * what it decides to report while someone is signed in.
 */
export const clientIssues = new ClientIssueTracker();

const OUTDATED_KEY = 'broccoli:outdated-reload';

/** The app is about to reload for code the server no longer serves. */
export function markOutdatedReload(): void {
  try {
    sessionStorage.setItem(OUTDATED_KEY, '1');
  } catch {
    // Without storage the report is lost with the page; the reload matters more.
  }
}

/** Whether the page loaded after such a reload; clears the mark. */
export function takeOutdatedReload(): boolean {
  try {
    const marked = sessionStorage.getItem(OUTDATED_KEY) !== null;
    sessionStorage.removeItem(OUTDATED_KEY);
    return marked;
  } catch {
    return false;
  }
}
