import { describe, expect, it } from "vitest";
import { changeNum, changeRef, forgeLabel, forgeTag, gitlabIssueUrl, isForgeUrl, onForge } from "./forge";

const MR = "https://gitlab.acme.example/group/gizmo/-/merge_requests/48";

describe("forgeLabel", () => {
  it("names GitHub from a github.com URL", () => {
    expect(forgeLabel("https://github.com/acme/widgets/pull/81")).toMatchObject({ name: "GitHub", change: "PR", sigil: "#" });
    expect(changeRef({ url: "https://github.com/acme/widgets/pull/81", number: 81 })).toBe("PR #81");
  });

  it("names GitLab from a merge request or issue path on any host", () => {
    expect(forgeLabel(MR)).toMatchObject({ name: "GitLab", change: "MR", sigil: "!" });
    expect(changeRef({ url: MR, number: 48 })).toBe("MR !48");
    expect(changeNum({ url: MR, number: 48 })).toBe("!48");
    expect(onForge("https://git.acme.example/group/gizmo/-/issues/7")).toBe("on GitLab");
    expect(onForge("https://gitlab.com/group/gizmo")).toBe("on GitLab");
  });

  it("falls back to the tracker, then GitHub, when the URL names no forge", () => {
    expect(forgeLabel({ url: null, tracker: "gitlab" }).name).toBe("GitLab");
    expect(forgeLabel({ url: "https://ci.example.test/build/3", tracker: "github" }).name).toBe("GitHub");
    expect(forgeLabel(null).name).toBe("GitHub");
    expect(forgeLabel("not a url").name).toBe("GitHub");
  });

  it("names only a forge other than GitHub in a tag", () => {
    expect(forgeTag("https://github.com/acme/widgets/pull/81")).toBe("");
    expect(forgeTag(MR)).toBe(" on GitLab");
  });

  it("builds a GitLab issue URL from a host-qualified reference, keeping a full URL as it is", () => {
    expect(gitlabIssueUrl("gitlab.acme.example/group/gizmo#7")).toBe("https://gitlab.acme.example/group/gizmo/-/issues/7");
    expect(gitlabIssueUrl("git.acme.example:8443/group/sub/gizmo#7")).toBe("https://git.acme.example:8443/group/sub/gizmo/-/issues/7");
    expect(gitlabIssueUrl("http://git.acme.example:8081/group/gizmo/-/issues/7")).toBe("http://git.acme.example:8081/group/gizmo/-/issues/7");
    expect(gitlabIssueUrl("gitlab/group/gizmo#7")).toBe("https://gitlab/group/gizmo/-/issues/7");
    expect(gitlabIssueUrl("[::1]:8443/group/gizmo#7")).toBe("https://[::1]:8443/group/gizmo/-/issues/7");
    expect(gitlabIssueUrl("acme/widgets#7")).toBeNull();
    expect(gitlabIssueUrl("github.com/acme/widgets#7")).toBeNull();
    expect(gitlabIssueUrl("PROJ-7")).toBeNull();
  });

  it("knows a forge URL from any other link", () => {
    expect(isForgeUrl("https://github.com/acme/widgets/issues/3")).toBe(true);
    expect(isForgeUrl(MR)).toBe(true);
    expect(isForgeUrl("https://ci.example.test/acme/widgets/issues/3")).toBe(false);
  });
});
