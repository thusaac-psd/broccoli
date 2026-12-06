import {
  PageLayout as BasePageLayout,
  type PageLayoutProps as BaseProps,
} from '@broccoli/web-sdk/ui';

import { Markdown } from '@/components/Markdown';

type PageLayoutProps = Omit<BaseProps, 'subtitle' | 'title'> & {
  title: string;
  /** Markdown, such as a contest's short description. */
  subtitle?: string;
};

/** The SDK's page frame, with a subtitle written in Markdown. */
export function PageLayout({ subtitle, ...props }: PageLayoutProps) {
  return (
    <BasePageLayout
      {...props}
      subtitle={subtitle ? <Markdown>{subtitle}</Markdown> : undefined}
    />
  );
}
