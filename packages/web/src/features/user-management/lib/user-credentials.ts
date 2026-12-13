import type { CreatedUser } from '@broccoli/web-sdk/auth';
import { downloadCsv, tableCsv } from '@broccoli/web-sdk/utils';

type Credentials = Pick<CreatedUser, 'username' | 'display_name' | 'password'>;

/**
 * The columns of a credentials file: the roster's own, so the file is a
 * roster the user import reads back, and a mail merge or a printout finds
 * every account's sign-in in one row.
 */
const COLUMNS = ['username', 'display_name', 'password'];

/** A password is copied character for character, so it is never marked. */
const OPTIONS = { verbatim: ['password'] };

function credentialsTable(users: readonly Credentials[]) {
  return {
    columns: COLUMNS,
    rows: users.map((user) => [
      user.username,
      user.display_name,
      user.password,
    ]),
  };
}

/** The accounts an import created, as the CSV text of their credentials. */
export function credentialsCsv(users: readonly Credentials[]): string {
  return tableCsv(credentialsTable(users), OPTIONS);
}

/** Saves the accounts an import created as the CSV file `filename`. */
export function downloadUserCredentials(
  users: readonly Credentials[],
  filename = 'user-credentials.csv',
) {
  downloadCsv(credentialsTable(users), filename, OPTIONS);
}
