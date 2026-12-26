import remarkCjkFriendly from 'remark-cjk-friendly';
import remarkGfm from 'remark-gfm';

/**
 * What every Markdown text is parsed with: GitHub's extensions, and emphasis
 * that closes beside Chinese punctuation. CommonMark decides where `**` opens
 * and closes by the spaces around words, so `**注意：**输出` would show its
 * asterisks.
 */
export const REMARK_PLUGINS = [remarkGfm, remarkCjkFriendly];
