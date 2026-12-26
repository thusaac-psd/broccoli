import type { ApiClient } from '@broccoli/web-sdk/api';
import type {
  AnswerClarificationsBody,
  Clarification,
  ClarificationJudges,
  ClarificationReply,
  ClarificationTemplate,
  CreateClarificationBody,
  CreateClarificationTemplateBody,
  ReplyClarificationBody,
  ResolveClarificationBody,
} from '@broccoli/web-sdk/clarification';

export async function fetchClarifications(
  apiClient: ApiClient,
  contestId: number,
): Promise<Clarification[]> {
  const { data, error } = await apiClient.GET('/contests/{id}/clarifications', {
    params: { path: { id: contestId } },
  });
  if (error) throw error;
  return (data.data ?? []) as Clarification[];
}

export async function createClarification(
  apiClient: ApiClient,
  contestId: number,
  body: CreateClarificationBody,
  idempotencyKey: string,
): Promise<Clarification> {
  const { data, error } = await apiClient.POST(
    '/contests/{id}/clarifications',
    {
      headers: { 'Idempotency-Key': idempotencyKey },
      params: { path: { id: contestId } },
      body,
    },
  );
  if (error) throw error;
  return data as Clarification;
}

export async function replyClarification(
  apiClient: ApiClient,
  contestId: number,
  clarificationId: number,
  body: ReplyClarificationBody,
  idempotencyKey: string,
): Promise<Clarification> {
  const { data, error } = await apiClient.POST(
    '/contests/{id}/clarifications/{clarification_id}/reply',
    {
      headers: { 'Idempotency-Key': idempotencyKey },
      params: { path: { id: contestId, clarification_id: clarificationId } },
      body,
    },
  );
  if (error) throw error;
  return data as Clarification;
}

export async function resolveClarification(
  apiClient: ApiClient,
  contestId: number,
  clarificationId: number,
  body: ResolveClarificationBody,
): Promise<Clarification> {
  const { data, error } = await apiClient.POST(
    '/contests/{id}/clarifications/{clarification_id}/resolve',
    {
      params: { path: { id: contestId, clarification_id: clarificationId } },
      body,
    },
  );
  if (error) throw error;
  return data as Clarification;
}

export async function setReplyPublic(
  apiClient: ApiClient,
  contestId: number,
  clarificationId: number,
  replyId: number,
  isPublic: boolean,
): Promise<ClarificationReply> {
  const { data, error } = await apiClient.POST(
    '/contests/{id}/clarifications/{clarification_id}/replies/{reply_id}/public',
    {
      params: {
        path: {
          id: contestId,
          clarification_id: clarificationId,
          reply_id: replyId,
        },
      },
      body: { is_public: isPublic },
    },
  );
  if (error) throw error;
  return data as ClarificationReply;
}

export async function claimClarification(
  apiClient: ApiClient,
  contestId: number,
  clarificationId: number,
  claimed: boolean,
  takeOver: boolean,
): Promise<Clarification> {
  const { data, error } = await apiClient.POST(
    '/contests/{id}/clarifications/{clarification_id}/claim',
    {
      params: { path: { id: contestId, clarification_id: clarificationId } },
      body: { claimed, take_over: takeOver },
    },
  );
  if (error) throw error;
  return data as Clarification;
}

export async function pinClarification(
  apiClient: ApiClient,
  contestId: number,
  clarificationId: number,
  pinned: boolean,
): Promise<Clarification> {
  const { data, error } = await apiClient.POST(
    '/contests/{id}/clarifications/{clarification_id}/pin',
    {
      params: { path: { id: contestId, clarification_id: clarificationId } },
      body: { pinned },
    },
  );
  if (error) throw error;
  return data as Clarification;
}

export async function answerClarifications(
  apiClient: ApiClient,
  contestId: number,
  body: AnswerClarificationsBody,
  idempotencyKey: string,
): Promise<Clarification[]> {
  const { data, error } = await apiClient.POST(
    '/contests/{id}/clarifications/answer',
    {
      headers: { 'Idempotency-Key': idempotencyKey },
      params: { path: { id: contestId } },
      body,
    },
  );
  if (error) throw error;
  return (data.data ?? []) as Clarification[];
}

export async function fetchClarificationTemplates(
  apiClient: ApiClient,
  contestId: number,
): Promise<ClarificationTemplate[]> {
  const { data, error } = await apiClient.GET(
    '/contests/{id}/clarifications/templates',
    { params: { path: { id: contestId } } },
  );
  if (error) throw error;
  return data.data;
}

export async function createClarificationTemplate(
  apiClient: ApiClient,
  contestId: number,
  body: CreateClarificationTemplateBody,
): Promise<ClarificationTemplate> {
  const { data, error } = await apiClient.POST(
    '/contests/{id}/clarifications/templates',
    { params: { path: { id: contestId } }, body },
  );
  if (error) throw error;
  return data;
}

export async function deleteClarificationTemplate(
  apiClient: ApiClient,
  contestId: number,
  templateId: number,
): Promise<void> {
  const { error } = await apiClient.DELETE(
    '/contests/{id}/clarifications/templates/{template_id}',
    { params: { path: { id: contestId, template_id: templateId } } },
  );
  if (error) throw error;
}

export async function fetchClarificationJudges(
  apiClient: ApiClient,
  contestId: number,
): Promise<ClarificationJudges> {
  const { data, error } = await apiClient.GET(
    '/contests/{id}/clarifications/judges',
    { params: { path: { id: contestId } } },
  );
  if (error) throw error;
  return data;
}

export async function setProblemJudges(
  apiClient: ApiClient,
  contestId: number,
  problemId: number,
  userIds: number[],
): Promise<ClarificationJudges> {
  const { data, error } = await apiClient.PUT(
    '/contests/{id}/clarifications/judges/{problem_id}',
    {
      params: { path: { id: contestId, problem_id: problemId } },
      body: { user_ids: userIds },
    },
  );
  if (error) throw error;
  return data;
}
