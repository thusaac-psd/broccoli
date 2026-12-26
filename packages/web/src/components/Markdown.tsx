import { cn, retryImport } from '@broccoli/web-sdk/utils';
import {
  type ComponentPropsWithoutRef,
  createContext,
  memo,
  Suspense,
  use,
  useMemo,
} from 'react';
import ReactMarkdown, { type Components, type Options } from 'react-markdown';

import { AuthImage } from '@/components/AuthImage';
import { AuthLink } from '@/components/AuthLink';

import { REMARK_PLUGINS } from './markdown-plugins';

interface MarkdownProps {
  children: string;
  className?: string;
  /** Rewrites link and image URLs before they are fetched or followed. */
  resolveUrl?: (url: string | undefined) => string | undefined;
  /**
   * Changes when a figure may have been replaced under its name: the figures
   * are asked for again, each staying on screen until its new copy is here.
   */
  revision?: string;
}

function markdownCellAlignClass(
  align: ComponentPropsWithoutRef<'td'>['align'],
) {
  switch (align) {
    case 'center':
      return 'text-center';
    case 'right':
      return 'text-right';
    case 'left':
    case 'justify':
    case 'char':
    case undefined:
      return 'text-left';
  }
}

type MathPlugins = Pick<Options, 'remarkPlugins' | 'rehypePlugins'>;

let mathPlugins: Promise<MathPlugins> | null = null;

/** The TeX plugins, imported on first use and shared from then on. */
function loadMath(): Promise<MathPlugins> {
  mathPlugins ??= retryImport(() => import('./markdown-math'));
  return mathPlugins;
}

/**
 * Renders Markdown with GitHub extensions, and TeX when the text has a `$`
 * (the only delimiter remark-math reads). Text without one never loads
 * KaTeX; text with one renders, invisibly, without math until it has.
 */
export function Markdown(props: MarkdownProps) {
  if (!props.children.includes('$')) return <MarkdownBody {...props} />;
  return (
    <Suspense
      fallback={
        <div className="invisible" aria-busy>
          <MarkdownBody {...props} />
        </div>
      }
    >
      <MathMarkdown {...props} />
    </Suspense>
  );
}

function MathMarkdown(props: MarkdownProps) {
  return <MarkdownBody {...props} math={use(loadMath())} />;
}

/** How the text being rendered reads its URLs, for its links and figures. */
const UrlContext = createContext<
  Pick<MarkdownProps, 'resolveUrl' | 'revision'>
>({});

function MarkdownLink({ href, children }: ComponentPropsWithoutRef<'a'>) {
  const { resolveUrl } = use(UrlContext);
  return (
    <AuthLink
      href={resolveUrl ? resolveUrl(href) : href}
      className="text-primary underline underline-offset-2 decoration-primary/40 hover:decoration-primary/80 transition-colors"
    >
      {children}
    </AuthLink>
  );
}

function MarkdownImage({ src, alt }: ComponentPropsWithoutRef<'img'>) {
  const { resolveUrl, revision } = use(UrlContext);
  return (
    <AuthImage
      src={resolveUrl ? resolveUrl(src) : src}
      revision={revision}
      alt={alt}
      className="rounded-md max-w-full my-3"
    />
  );
}

/**
 * One set of components for every text and render: React keeps an element only
 * while its type stays the same, so components made in a render would mount
 * every paragraph and figure anew each time the page around them renders.
 */
const COMPONENTS: Components = {
  h1: ({ children }: ComponentPropsWithoutRef<'h1'>) => (
    <h1 className="text-2xl font-bold mt-6 mb-2">{children}</h1>
  ),
  h2: ({ children }: ComponentPropsWithoutRef<'h2'>) => (
    <h2 className="text-xl font-semibold mt-5 mb-2">{children}</h2>
  ),
  h3: ({ children }: ComponentPropsWithoutRef<'h3'>) => (
    <h3 className="text-lg font-semibold mt-4 mb-1.5">{children}</h3>
  ),
  p: ({ children }: ComponentPropsWithoutRef<'p'>) => (
    <p className="text-sm leading-relaxed mb-3 text-foreground/90">
      {children}
    </p>
  ),
  ul: ({ children }: ComponentPropsWithoutRef<'ul'>) => (
    <ul className="text-sm list-disc pl-6 mb-3 space-y-1 text-foreground/90">
      {children}
    </ul>
  ),
  ol: ({ children }: ComponentPropsWithoutRef<'ol'>) => (
    <ol className="text-sm list-decimal pl-6 mb-3 space-y-1 text-foreground/90">
      {children}
    </ol>
  ),
  li: ({ children }: ComponentPropsWithoutRef<'li'>) => (
    <li className="leading-relaxed">{children}</li>
  ),
  blockquote: ({ children }: ComponentPropsWithoutRef<'blockquote'>) => (
    <blockquote className="border-l-[3px] border-foreground/20 pl-4 my-3 text-sm text-foreground/70 italic">
      {children}
    </blockquote>
  ),
  hr: () => <hr className="my-6 border-border" />,
  a: MarkdownLink,
  strong: ({ children }: ComponentPropsWithoutRef<'strong'>) => (
    <strong className="font-semibold text-foreground">{children}</strong>
  ),
  em: ({ children }: ComponentPropsWithoutRef<'em'>) => (
    <em className="italic">{children}</em>
  ),
  pre: ({ children }: ComponentPropsWithoutRef<'pre'>) => (
    <pre className="bg-muted/60 rounded-md p-4 my-3 overflow-x-auto text-sm leading-relaxed">
      {children}
    </pre>
  ),
  code({ children, className: codeClassName }) {
    // A fenced block has a language class, or (without a language)
    // ends in the newline before its closing fence; inline code has
    // neither.
    const isBlock = !!codeClassName || String(children).endsWith('\n');
    if (isBlock) {
      return <code className="font-mono text-sm">{children}</code>;
    }
    return (
      <code className="bg-muted text-foreground rounded px-1.5 py-0.5 text-sm font-mono">
        {children}
      </code>
    );
  },
  table: ({
    children,
    className,
    ...props
  }: ComponentPropsWithoutRef<'table'>) => (
    <div className="overflow-x-auto my-3 rounded-md border border-border">
      <table {...props} className={cn('w-full text-sm', className)}>
        {children}
      </table>
    </div>
  ),
  thead: ({
    children,
    className,
    ...props
  }: ComponentPropsWithoutRef<'thead'>) => (
    <thead {...props} className={cn('bg-muted/40', className)}>
      {children}
    </thead>
  ),
  th: ({
    align,
    children,
    className,
    ...props
  }: ComponentPropsWithoutRef<'th'>) => (
    <th
      {...props}
      align={align}
      className={cn(
        'px-3 py-2 font-medium text-foreground/80 border-b border-border',
        markdownCellAlignClass(align),
        className,
      )}
    >
      {children}
    </th>
  ),
  td: ({
    align,
    children,
    className,
    ...props
  }: ComponentPropsWithoutRef<'td'>) => (
    <td
      {...props}
      align={align}
      className={cn(
        'px-3 py-2 border-b border-border/50',
        markdownCellAlignClass(align),
        className,
      )}
    >
      {children}
    </td>
  ),
  img: MarkdownImage,
  input: ({ checked, ...props }: ComponentPropsWithoutRef<'input'>) => (
    <input
      {...props}
      checked={checked}
      disabled
      className="mr-2 rounded accent-primary"
    />
  ),
};

/** Parsed again only when the text or what renders it changes. */
const MarkdownBody = memo(function MarkdownBody({
  children,
  className,
  resolveUrl,
  revision,
  math,
}: MarkdownProps & { math?: MathPlugins }) {
  const urls = useMemo(
    () => ({ resolveUrl, revision }),
    [resolveUrl, revision],
  );
  return (
    <div className={className}>
      <UrlContext value={urls}>
        <ReactMarkdown
          children={children}
          remarkPlugins={
            math?.remarkPlugins
              ? [...REMARK_PLUGINS, ...math.remarkPlugins]
              : REMARK_PLUGINS
          }
          rehypePlugins={math?.rehypePlugins}
          components={COMPONENTS}
        />
      </UrlContext>
    </div>
  );
});
