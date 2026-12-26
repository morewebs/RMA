// What an empty conversation offers to begin with. A bot from a template has
// its own three; any other bot gets the ones every bot can do.

const BY_TEMPLATE = {
  'pr-reviewer': ['Review my open pull requests', 'What should I look at first?', 'Check the latest pull request for risky changes'],
  'ci-flake-investigator': ['Find out why the last build failed', 'Which tests fail most often?', 'Look for flaky tests this week'],
  'morning-repo-digest': ['Tell me what changed since yesterday', 'What needs my attention today?', 'Summarize this week'],
  'issue-triager': ['Sort the new issues', 'Which issues are most urgent?', 'Find duplicate issues'],
  'dependency-bumper': ['Which dependencies are out of date?', 'Check for security updates', 'Plan the next update'],
  'docs-syncer': ['Find docs that no longer match the code', 'What changed that the docs do not mention?', 'Check the README'],
  'security-scanner': ['Look for secrets in the code', 'Check the riskiest dependencies', 'Review the last change for security'],
  'release-notes-drafter': ['Draft notes for the next release', 'What shipped since the last release?', 'List the breaking changes'],
  'test-coverage-scout': ['Find code that has no tests', 'What should I test first?', 'Check the last change for missing tests'],
  'flaky-test-quarantine': ['Find flaky tests', 'Which tests should be set aside?', 'Check whether old ones pass again'],
  'accessibility-reviewer': ['Review the last change for accessibility', 'Find missing labels', 'Check the keyboard paths'],
  'stale-pr-nudger': ['Which pull requests are waiting?', 'What is blocking the oldest one?', 'Draft a reminder'],
}

const ANY = ['Plan my day', 'Look something up for me', 'What can you do?']

/// Up to three first messages for a bot, by the template it came from.
export function startersFor(botId = '') {
  return BY_TEMPLATE[botId] ?? BY_TEMPLATE[botId.replace(/-\d+$/, '')] ?? ANY
}
