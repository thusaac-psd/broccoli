import { API_LIMITS } from '@broccoli/web-sdk/api';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  Input,
  Label,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { BookmarkPlus, MessageSquareQuote, Trash2 } from 'lucide-react';
import { useId, useState } from 'react';

import {
  useClarificationTemplates,
  useCreateClarificationTemplate,
  useDeleteClarificationTemplate,
} from '../../hooks/use-clarifications';
import { isSendableMessage } from '../../message';

/**
 * The answers judges give over and over in every contest, in the judge's
 * language. They fill the reply box, where the judge can still edit them.
 */
const BUILT_IN = [
  'yes',
  'no',
  'asStated',
  'readStatement',
  'noComment',
  'ownSolution',
] as const;

/** How many canned replies it takes before the menu offers a search. */
const SEARCH_FROM = 10;

const BUILT_IN_TITLE = {
  yes: 'clarification.canned.builtin.yes.title',
  no: 'clarification.canned.builtin.no.title',
  asStated: 'clarification.canned.builtin.asStated.title',
  readStatement: 'clarification.canned.builtin.readStatement.title',
  noComment: 'clarification.canned.builtin.noComment.title',
  ownSolution: 'clarification.canned.builtin.ownSolution.title',
} as const satisfies Record<(typeof BUILT_IN)[number], string>;

const BUILT_IN_TEXT = {
  yes: 'clarification.canned.builtin.yes.text',
  no: 'clarification.canned.builtin.no.text',
  asStated: 'clarification.canned.builtin.asStated.text',
  readStatement: 'clarification.canned.builtin.readStatement.text',
  noComment: 'clarification.canned.builtin.noComment.text',
  ownSolution: 'clarification.canned.builtin.ownSolution.text',
} as const satisfies Record<(typeof BUILT_IN)[number], string>;

/**
 * Picks a canned reply into the reply box, and saves what is in the box as
 * one the contest's other judges can pick too.
 */
export function CannedReplies({
  contestId,
  draft,
  onPick,
}: {
  contestId: number;
  /** What the reply box holds, offered for saving. */
  draft: string;
  onPick: (text: string) => void;
}) {
  const { t } = useTranslation();
  const templates = useQueryState(useClarificationTemplates(contestId));
  const remove = useDeleteClarificationTemplate(contestId);
  const [saving, setSaving] = useState(false);
  const [query, setQuery] = useState('');
  const all =
    templates.status === 'data' || templates.status === 'empty'
      ? templates.data
      : [];
  const term = query.trim().toLocaleLowerCase();
  const has = (...texts: string[]) =>
    !term || texts.some((text) => text.toLocaleLowerCase().includes(term));
  // A contest can save up to 200; past a handful, finding one by eye in a
  // menu is slower than typing a word of it.
  const searchable = all.length + BUILT_IN.length > SEARCH_FROM;
  const saved = all.filter((tpl) => has(tpl.title, tpl.content));
  const builtIn = BUILT_IN.filter((key) =>
    has(t(BUILT_IN_TITLE[key]), t(BUILT_IN_TEXT[key])),
  );

  return (
    <>
      <DropdownMenu onOpenChange={(open) => !open && setQuery('')}>
        <DropdownMenuTrigger asChild>
          <Button variant="outline" size="sm" className="h-8 gap-1.5">
            <MessageSquareQuote className="h-3.5 w-3.5" />
            {t('clarification.canned.trigger')}
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent
          align="start"
          className="max-h-[min(70vh,32rem)] w-80 overflow-y-auto"
        >
          {searchable && (
            <div className="sticky top-0 z-10 -mx-1 -mt-1 bg-popover p-1.5">
              <Input
                autoFocus
                aria-label={t('clarification.canned.search')}
                placeholder={t('clarification.canned.search')}
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                // The menu reads letters as jumps to an item; here they are
                // the search. Arrows and Escape still drive the menu.
                onKeyDown={(e) => {
                  if (
                    !['ArrowDown', 'ArrowUp', 'Escape', 'Tab'].includes(e.key)
                  ) {
                    e.stopPropagation();
                  }
                }}
                className="h-8"
              />
            </div>
          )}
          {term && saved.length === 0 && builtIn.length === 0 && (
            <p className="px-2 py-3 text-center text-xs text-muted-foreground">
              {t('clarification.canned.noMatch')}
            </p>
          )}
          {saved.length > 0 && (
            <>
              <DropdownMenuLabel className="text-xs text-muted-foreground">
                {t('clarification.canned.contest')}
              </DropdownMenuLabel>
              {saved.map((tpl) => (
                <DropdownMenuItem
                  key={tpl.id}
                  className="group flex items-start gap-2"
                  onSelect={() => onPick(tpl.content)}
                >
                  <span className="min-w-0 flex-1">
                    <span className="block truncate font-medium">
                      {tpl.title}
                    </span>
                    <span className="block truncate text-xs text-muted-foreground">
                      {tpl.content}
                    </span>
                  </span>
                  <WithTooltip
                    content={t('clarification.canned.delete', {
                      title: tpl.title,
                    })}
                  >
                    <button
                      type="button"
                      aria-label={t('clarification.canned.delete', {
                        title: tpl.title,
                      })}
                      className="rounded p-1 text-muted-foreground opacity-60 hover:bg-muted hover:text-destructive group-hover:opacity-100"
                      onClick={(e) => {
                        e.preventDefault();
                        e.stopPropagation();
                        remove.mutate(tpl.id);
                      }}
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </WithTooltip>
                </DropdownMenuItem>
              ))}
              <DropdownMenuSeparator />
            </>
          )}
          {templates.status === 'error' && (
            <>
              <DropdownMenuItem
                onSelect={(e) => {
                  e.preventDefault();
                  templates.retry();
                }}
                className="text-destructive"
              >
                {t('clarification.canned.loadFailed')}
              </DropdownMenuItem>
              <DropdownMenuSeparator />
            </>
          )}
          {builtIn.length > 0 && (
            <DropdownMenuLabel className="text-xs text-muted-foreground">
              {t('clarification.canned.standard')}
            </DropdownMenuLabel>
          )}
          {builtIn.map((key) => (
            <DropdownMenuItem
              key={key}
              onSelect={() => onPick(t(BUILT_IN_TEXT[key]))}
            >
              <span className="min-w-0 flex-1">
                <span className="block truncate font-medium">
                  {t(BUILT_IN_TITLE[key])}
                </span>
                <span className="block truncate text-xs text-muted-foreground">
                  {t(BUILT_IN_TEXT[key])}
                </span>
              </span>
            </DropdownMenuItem>
          ))}
          <DropdownMenuSeparator />
          <DropdownMenuItem
            disabled={!isSendableMessage(draft)}
            onSelect={() => setSaving(true)}
          >
            <BookmarkPlus className="mr-2 h-4 w-4" />
            {t('clarification.canned.saveDraft')}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      {saving && (
        <SaveCannedReplyDialog
          contestId={contestId}
          content={draft}
          onClose={() => setSaving(false)}
        />
      )}
    </>
  );
}

function SaveCannedReplyDialog({
  contestId,
  content,
  onClose,
}: {
  contestId: number;
  content: string;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const titleId = useId();
  const create = useCreateClarificationTemplate(contestId);
  const [title, setTitle] = useState(() =>
    content.trim().split('\n')[0].slice(0, 40),
  );
  const ready = title.trim().length > 0 && title.trim().length <= 80;

  const save = () => {
    if (!ready || create.isPending) return;
    create.mutate(
      { title: title.trim(), content: content.trim() },
      { onSuccess: onClose },
    );
  };

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t('clarification.canned.saveTitle')}</DialogTitle>
        </DialogHeader>
        <div className="space-y-4 py-2">
          <div className="space-y-2">
            <Label htmlFor={titleId}>{t('clarification.canned.name')}</Label>
            <Input
              id={titleId}
              value={title}
              maxLength={API_LIMITS.cannedReplyTitleMaxChars}
              onChange={(e) => setTitle(e.target.value)}
              onKeyDown={(e) => e.key === 'Enter' && save()}
            />
            <p className="text-xs text-muted-foreground">
              {t('clarification.canned.nameHint')}
            </p>
          </div>
          <div className="max-h-40 overflow-y-auto whitespace-pre-wrap rounded-md border bg-muted/40 p-3 text-sm">
            {content.trim()}
          </div>
        </div>
        <DialogFooter>
          <Button variant="outline" onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button onClick={save} disabled={!ready || create.isPending}>
            {t('clarification.canned.save')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
