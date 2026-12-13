import { Search } from 'lucide-react';

import { Input } from '@/ui/input';
import { cn } from '@/utils';

/**
 * A list's search box: a magnifier before the text, the placeholder as its
 * name, the height of the filters beside it.
 */
export function SearchInput({
  value,
  onChange,
  placeholder,
  onEnter,
  type = 'text',
  className,
}: {
  value: string;
  onChange: (next: string) => void;
  /** What can be searched for; also the box's accessible name. */
  placeholder: string;
  onEnter?: () => void;
  /** `search` announces it as a search box (and gives it a clear button). */
  type?: 'text' | 'search';
  className?: string;
}) {
  return (
    <div className={cn('relative w-full', className)}>
      <Search
        aria-hidden
        className="pointer-events-none absolute top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground"
        style={{ insetInlineStart: '0.625rem' }}
      />
      <Input
        type={type}
        aria-label={placeholder}
        placeholder={placeholder}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={
          onEnter
            ? (e) => {
                if (e.key === 'Enter') onEnter();
              }
            : undefined
        }
        className="h-8 text-sm"
        style={{ paddingInlineStart: '2rem' }}
      />
    </div>
  );
}
