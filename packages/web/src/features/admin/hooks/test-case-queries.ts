/** The cache key of a problem's test case list. */
export function testCasesQueryKey(problemId: number) {
  return ['test-cases', problemId] as const;
}

/** The cache key of the problem's stored configs its plugins now refuse. */
export function problemConfigIssuesQueryKey(problemId: number) {
  return ['problem-config-issues', problemId] as const;
}
