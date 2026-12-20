import type { Reporter } from "@playwright/test/reporter";

export default class BoardShards implements Reporter {
  preprocess: Reporter["preprocess"] = async ({ config, suite, testRun }) => {
    const { shard } = config;
    if (!shard || config.projects.some((project) => project.dependencies.length || project.teardown)) return;
    const tests = suite.allTests();
    if (tests.some((test) => testRun.mode(test.parent) !== "parallel")) return;

    testRun.skipSharding();
    for (const [index, test] of tests.entries()) {
      if (index % shard.total !== shard.current - 1) testRun.exclude(test);
    }
  };

  printsToStdio() {
    return false;
  }
}
