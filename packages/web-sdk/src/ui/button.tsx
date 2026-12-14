import { Slot } from '@radix-ui/react-slot';
import { cva, type VariantProps } from 'class-variance-authority';
import * as React from 'react';

import { Tooltip, TooltipContent, TooltipTrigger } from '@/ui/tooltip';
import { useInTooltip } from '@/ui/tooltip-scope';
import { cn } from '@/utils';

const buttonVariants = cva(
  'inline-flex items-center justify-center gap-2 whitespace-nowrap rounded-md text-sm font-medium transition-colors focus-visible:outline-hidden focus-visible:ring-1 focus-visible:ring-ring disabled:pointer-events-none disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:size-4 [&_svg]:shrink-0',
  {
    variants: {
      variant: {
        default:
          'bg-primary-solid text-primary-solid-foreground shadow-sm hover:bg-primary-solid/90',
        destructive:
          'bg-destructive text-destructive-foreground shadow-xs hover:bg-destructive/90',
        outline:
          'border border-input bg-background shadow-xs hover:bg-accent hover:text-accent-foreground',
        secondary:
          'bg-secondary text-secondary-foreground shadow-xs hover:bg-secondary/80',
        ghost: 'hover:bg-accent hover:text-accent-foreground',
        link: 'text-primary underline-offset-4 hover:underline',
      },
      size: {
        default: 'h-9 px-4 py-2',
        sm: 'h-8 rounded-md px-3 text-xs',
        lg: 'h-10 rounded-md px-8',
        icon: 'h-9 w-9',
      },
    },
    defaultVariants: {
      variant: 'default',
      size: 'default',
    },
  },
);

type ButtonVariantProps = VariantProps<typeof buttonVariants>;

interface ButtonBaseProps
  extends React.ButtonHTMLAttributes<HTMLButtonElement>,
    Omit<ButtonVariantProps, 'size'> {
  asChild?: boolean;
}

/**
 * An icon-only button (`size="icon"`) shows no text, so its name for
 * assistive technology and its hover tooltip both come from the required
 * `aria-label` (or a `title`, when the tooltip should say more than the
 * name). The tooltip is the app's own, on hover and keyboard focus; a button
 * that is already another tooltip's trigger shows only that one.
 */
export type ButtonProps = ButtonBaseProps &
  (
    | { size?: Exclude<ButtonVariantProps['size'], 'icon'> }
    | { size: 'icon'; 'aria-label': string }
  );

const Button = ({
  ref,
  className,
  variant,
  size,
  asChild = false,
  ...props
}: ButtonProps & { ref?: React.RefObject<HTMLButtonElement | null> }) => {
  const Comp = asChild ? Slot : 'button';
  const inTooltip = useInTooltip();
  if (size !== 'icon') {
    return (
      <Comp
        className={cn(buttonVariants({ variant, size, className }))}
        ref={ref}
        {...props}
      />
    );
  }
  const { title, ...rest } = props;
  const tip = title ?? props['aria-label'];
  const button = (
    <Comp
      className={cn(buttonVariants({ variant, size, className }))}
      ref={ref}
      {...rest}
    />
  );
  if (inTooltip || !tip) return button;
  return (
    <Tooltip>
      <TooltipTrigger asChild>{button}</TooltipTrigger>
      <TooltipContent>{tip}</TooltipContent>
    </Tooltip>
  );
};
Button.displayName = 'Button';

export { Button, buttonVariants };
