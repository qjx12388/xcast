import { getPreferenceValues } from '@xcast/sdk';
import { runSearchIssues } from './api.mjs';

export default async function searchIssues(input) {
  const prefs = getPreferenceValues();
  return runSearchIssues(input, prefs?.apiKey);
}
