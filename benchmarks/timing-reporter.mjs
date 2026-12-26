import { PluginKind, declareClassPlugin } from '@stryker-mutator/api/plugin';
import fs from 'node:fs';
const out = process.env.TIMING_OUT;
const write = (event, data = {}) => fs.appendFileSync(out, JSON.stringify({ t: Date.now(), event, ...data }) + '\n');
class TimingReporter {
  onDryRunCompleted(e) {
    write('dry-run-completed', { timing: e.timing, staticHits: Object.keys(e.result.mutantCoverage?.static ?? {}).length, perTestHits: new Set(Object.values(e.result.mutantCoverage?.perTest ?? {}).flatMap(c => Object.keys(c))).size, tests: e.result.tests.map(t => ({ id: t.id, ms: t.timeSpentMs, file: t.fileName })), });
  }
  onMutationTestingPlanReady(e) {
    write('plan-ready', { plans: e.mutantPlans.map(p => ({ id: p.mutant.id, plan: p.plan, static: p.mutant.static, netTime: p.netTime, activation: p.runOptions?.mutantActivation, reload: p.runOptions?.reloadEnvironment, filter: p.runOptions?.testFilter?.length ?? null, timeout: p.runOptions?.timeout })) });
  }
  onMutantTested(r) { write('mutant', { id: r.id, status: r.status, tests: r.testsCompleted, static: r.static }); }
  onMutationTestReportReady() { write('report-ready'); }
}
export const strykerPlugins = [declareClassPlugin(PluginKind.Reporter, 'timing', TimingReporter)];
