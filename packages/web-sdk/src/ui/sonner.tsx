import { Toaster as SonnerToaster } from 'sonner';

import type { Theme } from '@/theme/types';

export type ToasterProps = React.ComponentProps<typeof SonnerToaster> & {
  theme?: Theme;
};

function Toaster(props: ToasterProps) {
  const { theme, ...rest } = props;

  return (
    <SonnerToaster
      theme={theme}
      className="toaster group"
      toastOptions={{
        classNames: {
          toast:
            'group toast group-[.toaster]:bg-background group-[.toaster]:text-foreground group-[.toaster]:border-border group-[.toaster]:shadow-lg',
          description: 'group-[.toast]:text-muted-foreground',
          actionButton:
            'group-[.toast]:bg-primary-solid group-[.toast]:text-primary-solid-foreground',
          cancelButton:
            'group-[.toast]:bg-muted group-[.toast]:text-muted-foreground',
        },
      }}
      {...rest}
    />
  );
}

export { Toaster };
