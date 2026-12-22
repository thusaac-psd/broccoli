import * as React from 'react';

import { useTranslation } from '@/i18n';
import { useCollectedPage } from '@/ui/nav-pages';
import {
  SidebarMenuBadge,
  SidebarMenuButton,
  SidebarMenuItem,
} from '@/ui/sidebar';

export interface SidebarNavItemProps {
  /** The page's name, also the tooltip when the sidebar is collapsed. */
  label: string;
  icon: React.ComponentType<{ className?: string }>;
  isActive: boolean;
  /** A count of new things behind the item, shown when above 0. */
  badge?: number;
  /** The badge counts alerts (red), not news (primary). */
  badgeTone?: 'news' | 'alert';
  /** What the badge counts, read aloud; "{count} new" when unset. */
  badgeLabel?: string;
  /**
   * The link, such as react-router's `<Link to="…" />`, without children:
   * the icon and label are put inside it.
   */
  children: React.ReactElement<{ children?: React.ReactNode; to?: unknown }>;
}

const BADGE_TONE = {
  // The base badge darkens its text on a hovered or active row, which reads
  // black on these colours, so the foreground is pinned.
  news: 'bg-primary-solid text-primary-solid-foreground peer-hover/menu-button:text-primary-solid-foreground peer-data-[active=true]/menu-button:text-primary-solid-foreground',
  alert:
    'bg-destructive text-destructive-foreground peer-hover/menu-button:text-destructive-foreground peer-data-[active=true]/menu-button:text-destructive-foreground',
} as const;

/**
 * One page in the sidebar. The host's own items and every plugin's use it, so
 * a page a plugin adds looks and behaves like a built-in one, and the staff
 * search finds it.
 */
export function SidebarNavItem({
  label,
  icon: Icon,
  isActive,
  badge,
  badgeTone = 'news',
  badgeLabel,
  children,
}: SidebarNavItemProps) {
  const { t } = useTranslation();
  const { to } = children.props;
  const collected = useCollectedPage({
    label,
    icon: Icon,
    to: typeof to === 'string' ? to : '',
  });
  if (collected) return null;
  return (
    <SidebarMenuItem>
      <SidebarMenuButton asChild isActive={isActive} tooltip={label}>
        {React.cloneElement(
          children,
          undefined,
          <>
            <Icon className={isActive ? 'text-sidebar-primary' : undefined} />
            <span>{label}</span>
          </>,
        )}
      </SidebarMenuButton>
      {!!badge && badge > 0 && (
        <SidebarMenuBadge
          className={BADGE_TONE[badgeTone]}
          role="status"
          aria-label={
            badgeLabel ??
            (badgeTone === 'alert'
              ? t('sidebar.alertCount', { count: badge })
              : t('sidebar.newCount', { count: badge }))
          }
        >
          {badge}
        </SidebarMenuBadge>
      )}
    </SidebarMenuItem>
  );
}
