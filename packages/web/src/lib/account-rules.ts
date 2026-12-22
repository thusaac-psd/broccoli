import { API_LIMITS } from '@broccoli/web-sdk/api';

// What an account's name and password may be, checked before a form or a
// roster is sent. The server checks them too.

/** Whether `username` is one an account can have. */
export function isValidUsername(username: string): boolean {
  return (
    username.length <= API_LIMITS.usernameMaxChars &&
    /^[A-Za-z0-9_]+$/.test(username)
  );
}

/** Whether `name`, trimmed, is a display name an account can have. */
export function isValidDisplayName(name: string): boolean {
  return (
    [...name].length <= API_LIMITS.displayNameMaxChars &&
    !/[\p{Cc}\uFFFD]/u.test(name)
  );
}

/** Whether `password` is one an account can have: its length in bytes. */
export function isValidPassword(password: string): boolean {
  const bytes = new TextEncoder().encode(password).length;
  return (
    bytes >= API_LIMITS.passwordMinBytes && bytes <= API_LIMITS.passwordMaxBytes
  );
}
