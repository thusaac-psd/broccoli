import { API_LIMITS } from '@broccoli/web-sdk/api';

export function isSendableMessage(content: string): boolean {
  const length = content.trim().length;
  return length > 0 && length <= API_LIMITS.messageMaxChars;
}
