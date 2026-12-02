# Perception-based UI judging: survey and recommendation

Research survey for [#525](https://github.com/OttoOps/t3-codemode/issues/525),
under the [#380](https://github.com/OttoOps/t3-codemode/issues/380) board-ux
epic. It asks how to judge whether a person can read the board. The
[#383](https://github.com/OttoOps/t3-codemode/issues/383) protocol in
[`judging-strategy.md`](../judging-strategy.md) checks that today only through
my timed cold look in Condition 1. Its Layer 1 model readers test operational
comprehension and record the steps needed to answer, and its Layer 2 judges
compare UX quality across subjects.
The survey ends with a recommended method and its cost per round. Nothing in the panel,
`judging-strategy.md` or the calibration scripts changes until I approve the
recommendation. The second PR of #525 applies it.

## Summary

- **Every source I found points the same way.** Frontier vision models
  read text far better than they judge how it looks, and their predicted gaze
  matches a person's first glance worse than it matches long, exploratory
  viewing. I found no published method that makes a model reading a
  screenshot a valid stand-in for a person's glance, and nothing suggests a
  stronger panel closes the `G1` gap from round 2.
- **People are measured with timed, ground-truthed tasks.** HCI practice
  measures a glance with a short exposure or a first-click task scored against
  ground truth. Operator displays add freeze-and-query probes, and workload is
  rated after the task. My timed `G1` look is already the right instrument; it
  needs a fixed protocol and a hard gate.
- **Much of what slowed me can be measured in code.** That covers
  contrast, text size, wrapped lines per card, identifiers per card, text
  density and visual clutter per region. All of it is deterministic, runs on
  the CPU, and a model reading every word cannot pass it.
- **A downscaled still makes model readers fail on legibility, though not
  in the order I did.** In a six-run pilot on the round 2 `G1` stills,
  a reader at one third scale confused `#59` with `#64` on Dispatch, as I did,
  yet read Workspace correctly, which I found harder. It stays a diagnostic.
- **The private pipeline's graders read spacing and hierarchy well for
  reasons that carry over.** They are anchored to owner-approved example
  stills, they apply the owner's own words as pass/fail rules before any score,
  they measure geometry in code, and they compare candidates blind and pairwise
  at the size a person meets them. All four carry over, while its single
  grader per unit does not fit a three-family panel.

The recommendation is in [Recommended method](#recommended-method), and its
cost is in [Cost per round](#cost-per-round).

## What round 2 showed

In the second [#398](https://github.com/OttoOps/t3-codemode/issues/398) round,
three Claude readers named all four waiting tickets and their replies exactly,
in 4 to 7 seconds, on the 1920x1080 `G1` stills of both layouts
([`fixture/iter1/round-2/README.md`](../fixture/iter1/round-2/README.md#g1)).
I took 18 seconds on Dispatch, gave an incomplete and unsure answer, and could
not finish Workspace. The text was all there, so a model that turns the still
into words and searches them finds every ticket. The density, the contrast,
the two-line prompt and the three numbers on the `#17` card slowed me down and
never reached the model's answer.
[#524](https://github.com/OttoOps/t3-codemode/issues/524) carries the board fix;
this survey is about the measurement.

## 1. How people test dense operational displays

### Glanceability is timed identification

- Matthews defines glanceability as "quick intake of visual information with
  low cognitive effort" and gives evaluation criteria per kind of peripheral
  display
  ([Matthews 2007, UC Berkeley EECS-2007-56](https://www2.eecs.berkeley.edu/Pubs/TechRpts/2007/EECS-2007-56.html)).
- In Matthews et al.'s dual-task study, the glance itself averaged 34 ms of a
  1931 ms reaction time, and peripheral processing took most of the rest. For
  learned renditions, text "led to slower reaction times than all other
  renditions" and was slower with a large set of items than a small one
  ([Matthews et al. 2006, EECS-2006-173, PDF](https://www2.eecs.berkeley.edu/Pubs/TechRpts/2006/Archive/EECS-2006-173.pdf)).
  The Needs you cards are text, and the board shows a large set of them.
- Stephen Few's definition of a dashboard requires information "consolidated
  on a single computer screen so it can be monitored at a glance"
  ([Few, Perceptual Edge, 2017](https://www.perceptualedge.com/blog/?p=2793)).
  NN/g names 2D position and length as the preattentive attributes that map
  onto quantity
  ([Laubheimer, NN/g, 2017](https://www.nngroup.com/articles/dashboards-preattentive/)).

### Time-limited exposure and first-click tests

- NN/g says five seconds is "too short for reading copy or noticing details
  like specific fonts", so a five-second test measures a first impression. Its
  first-click test gives the participant a task and ends at the first click
  ([Chan, NN/g, 2024](https://www.nngroup.com/articles/testing-visual-design/)).
  "Which tickets wait on me, and what reply does each want" is a search task,
  which puts it closer to a first-click test than to a five-second impression
  test.
- Lyssna's five-second test shows the image once, for 5 seconds by default and
  up to 90, and participants answer from recall
  ([Lyssna help](https://help.lyssna.com/en/articles/4952945-five-second-test-sections)).
- Kuric et al. showed web pages of varied complexity for 2, 5 and 10 seconds
  and found that "visually complex stimuli viewed for too short a time link to
  a problem with identifying the web page purpose"
  ([Kuric et al., Behaviour & Information Technology 43(13), 2024](https://ideas.repec.org/a/taf/tbitxx/v43y2024i13p3209-3236.html)).

### Situation awareness on operator displays

- SAGAT freezes the task and asks the operator about the current state, and
  SPAM asks live and times the answer. Endsley's meta-analysis of 243 studies
  found SAGAT sensitive in 94% of them and SPAM in 64%, with both equally
  predictive of performance. SPAM intruded on the task in 40% of studies
  ([Endsley, Human Factors 63(1), 2021, DOI 10.1177/0018720819875376](https://doi.org/10.1177/0018720819875376)).
  Endsley developed SAGAT, so the author has a stake in the result.
- ISA-101 is the process-control standard for operator screens, and its
  companion report ISA-TR101.02-2019 covers "designing, auditing, validating
  and managing changes to HMIs"
  ([ISA-101 standards page](https://www.isa.org/standards-and-publications/isa-standards/isa-101-standards)).
  The standard text is paywalled, so I have not read its test procedures.

### Workload and eye tracking

- NASA-TLX rates workload on six subscales, weighted by 15 pairwise comparisons
  ([Hart, NASA Ames, 1986](https://ntrs.nasa.gov/citations/20000021488)).
- In Casali and Wierwille's comparison of workload measures, rating scales, a
  secondary time-estimation task and pupil diameter picked up load changes,
  while the primary-task performance measures did not
  ([Human Factors 25(6), 1983, DOI 10.1177/001872088302500602](https://doi.org/10.1177/001872088302500602)).
- Tobii defines time to first fixation as "how long it took for participants
  to notice the object or area of interest", and reads a high fixation count on
  one area as a sign of difficulty
  ([Tobii XR metrics](https://developer.tobii.com/xr/learn/analytics/fundamentals/metrics)).

### Clutter, density, contrast and size

- Rosenholtz, Li and Nakano's Feature Congestion, Subband Entropy and Edge
  Density measures "operate on arbitrary images" and "correlate well with
  search performance in complex imagery". Only Feature Congestion accounts for
  colour variability
  ([Journal of Vision 7(2):17, 2007](https://doi.org/10.1167/7.2.17);
  MATLAB reference code at
  [MIT DSpace 1721.1/37593](https://dspace.mit.edu/handle/1721.1/37593), no
  license stated).
- Tullis proposed overall density, local density, grouping and layout
  complexity as objective measures of alphanumeric screens, computable without
  collecting performance data
  ([Human Factors 25(6), 1983, DOI 10.1177/001872088302500604](https://doi.org/10.1177/001872088302500604)).
- WCAG 2.2 SC 1.4.3 requires 4.5:1 contrast for normal text and 3:1 for large
  text ([W3C](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html)),
  and SC 1.4.11 requires 3:1 for UI components and meaningful graphics
  ([W3C](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html)).
- The September 2026 WCAG 3 working draft says "the contrast algorithm used in
  WCAG 3 is yet to be determined"
  ([W3C WCAG 3.0 draft](https://www.w3.org/TR/wcag-3.0/)). APCA calls itself
  developmental and in public beta
  ([apca-w3 README](https://github.com/Myndex/apca-w3)).
- Legge and Bigelow put the fluent reading range at about 0.2° to 2° of
  x-height ([Journal of Vision 11(5):8, 2011](https://doi.org/10.1167/11.5.8)).
  With the monitor size and viewing distance recorded once, the board's x-height
  in pixels converts to degrees.

## 2. Automated and model-based UI evaluation

### Saliency and attention prediction

- UEyes holds eye-tracking data from 62 people on 1,980 screenshots of web
  pages, desktop and mobile UIs and posters, with saliency maps at 1, 3 and 7
  seconds of viewing and the retrained models UMSI++, DeepGaze++ and PathGAN++
  ([Jiang et al., CHI 2023](https://userinterfaces.aalto.fi/ueyeschi23)). The
  dataset is CC BY 4.0 ([Zenodo](https://zenodo.org/record/8010312)).
- UMSI predicts importance on graphic designs, mobile UIs included, and saliency
  on natural images with one model
  ([Fosco et al., UIST 2020](https://arxiv.org/abs/2008.02912)). Bylinskii et
  al.'s earlier importance model learns from human clicks and annotations
  rather than eye tracking ([UIST 2017](https://arxiv.org/abs/1708.02660)).
- EyeFormer predicts whole scanpaths, fixation durations included, and can
  personalise to one user from a few samples
  ([Jiang et al., UIST 2024](https://arxiv.org/abs/2404.10163)).
- UIGaze compared nine vision-language models' predicted gaze on UEyes with
  human saliency at 1, 3 and 7 seconds of viewing. GPT-5.4's correlation went
  0.217, 0.326, 0.408 and Claude Opus 4.6's 0.227, 0.303, 0.344, which the
  authors read as models that "fundamentally fail to model initial fixations"
  ([Song et al., arXiv 2604.26352, 2026](https://arxiv.org/html/2604.26352)).

### Clutter and density metrics

- Aalto Interface Metrics (AIM) packages 17 perception metrics as a service,
  among them edge density, contour congestion, figure-ground contrast, white
  space, grid quality and saliency
  ([Oulasvirta et al., UIST 2018 Adjunct](https://acris.aalto.fi/ws/portalfiles/portal/30261274/ELEC_oulasvirta_et_al_2018_002_.pdf);
  [aalto-ui/aim](https://github.com/aalto-ui/aim), MIT).
- On natural scenes, F-SUM
  ([below](#where-model-perception-departs-from-a-persons)) predicted how long
  people take to understand an image better than clutter and visual-complexity
  metrics did, so a clutter score is a baseline to beat.

### Contrast checks

- axe-core's `color-contrast` rule checks WCAG 1.4.3 from the DOM. It skips
  text over a background image, and it returns "incomplete" for opacity,
  gradients, pseudo-element backgrounds and overlapping elements
  ([Deque rule docs](https://dequeuniversity.com/rules/axe/4.10/color-contrast)).
  Lighthouse's contrast audit runs on axe
  ([Chrome docs](https://developer.chrome.com/docs/lighthouse/accessibility/scoring)).
- No open tool I found computes contrast from the pixels of a web screenshot.
  Google's Android Accessibility Test Framework does it for Android with a
  `ContrastSwatch` over "a section of a screenshot bitmap"
  ([ATF for Android](https://github.com/google/Accessibility-Test-Framework-for-Android),
  Apache-2.0), which is a method to port.

### Vision models as UI judges

- On 30 UIs rated by crowd workers, multimodal models matched human
  preferences "on some dimensions but diverge on others". Overall pairwise
  accuracy was about 60% for Claude 3.5 Sonnet and GPT-4o, and Ease of Use was
  near chance at 47% to 52%
  ([Luera et al., arXiv 2510.08783, 2025](https://arxiv.org/html/2510.08783v1)).
- On its combined benchmark, part of which uses generated defects rather than
  designer ratings, UIClip picked the preferred screen 75% of the time against
  GPT-4V's 52%, while the 12 designers agreed with each other at a
  Krippendorff's alpha of 0.37 ([Wu et al., arXiv 2404.12500, 2024](https://arxiv.org/html/2404.12500)).
- Designers rated 52% of GPT-4's heuristic UI feedback accurate, 19% partly
  and 29% not, and 62% of the violations experts found were found only by
  humans ([Duan et al., CHI 2024](https://arxiv.org/html/2403.13139)).
  Few-shot prompting with the UICrit critique dataset of 3,059 critiques
  raised the quality of LLM feedback by 55%
  ([Duan et al., UIST 2024](https://arxiv.org/abs/2407.08850)).
- On Design2Code, frontier models "mostly lag in recalling visual elements and
  generating correct layout designs"
  ([Si et al., NAACL 2025](https://arxiv.org/abs/2403.03163)).
- Asked to judge the visual complexity of search result pages, models agreed
  with people at a Cohen's kappa of 0.071 even with diagnostic prompting, and
  weighted badge clutter where people weighted content similarity
  ([arXiv 2512.00082, 2025](https://arxiv.org/abs/2512.00082)).

### Where model perception departs from a person's

- Models read text "near-perfect" yet are "largely typography-blind" on font,
  size and style ([Zhou et al., arXiv 2603.08497, 2026](https://arxiv.org/abs/2603.08497)).
  A model reading every word says nothing about whether a person finds the
  text too small.
- The smallest text a model reads half the time is 6 pixels or less on a small
  image. When detail was lost, Gemini gave a confident wrong answer in 43% to
  48% of those cases and Claude in 5% to 9%
  ([arXiv 2611.22709, 2026](https://arxiv.org/abs/2611.22709)).
- Four models averaged 58% on visual tasks that people get 100% right, such as
  counting overlapping circles
  ([Rahmanzadehgervi et al., ACCV 2024](https://arxiv.org/abs/2407.06581)), and
  frontier models "barely exceed random accuracy" on tasks that integrate
  evidence across distant parts of an image
  ([Berman and Deng, NeurIPS 2025](https://arxiv.org/abs/2507.13361)).
- Peripheral vision keeps summary statistics over pooling regions "which grow
  linearly with eccentricity"
  ([Rosenholtz et al., Journal of Vision 12(4):14, 2012](https://pmc.ncbi.nlm.nih.gov/articles/PMC4032502)).
  With that simulated, neural networks still detect objects worse than people
  and "struggle to capture human-like sensitivity to peripheral clutter"
  ([Harrington et al., COCO-Periph, ICLR 2024](https://iclr.cc/virtual/2024/poster/18811)).
- F-SUM feeds a vision-language model foveated views at several fixation points
  and predicts people's time to understand a scene: r = 0.47 with reaction
  time (N = 17), 0.51 with saccade count, and -0.56 with description accuracy
  under limited viewing (N = 16), which exceeds clutter and complexity metrics
  ([Wen et al., arXiv 2505.12660, 2025](https://arxiv.org/abs/2505.12660)). It
  is the closest published template for a human-limited model probe, and its
  authors tested it on natural scenes only.

## 3. Tools and local models for this machine

I checked each license in the repository or model card. This machine has one
32 GB GPU shared with production inference, and a side job starts only when the
machine's [GPU policy](#gpu-use) finds enough free memory. The VLM sizes below
are file sizes of the published GGUF artifacts, which is not proof that a job
fits beside production.

| Need | Tool | License | Runs on | Fit |
| --- | --- | --- | --- | --- |
| Capture and element boxes | [Playwright MCP](https://github.com/microsoft/playwright-mcp) or the Playwright library the board's capture scripts already use | Apache-2.0 | CPU | Element boxes, computed styles and stills at exact viewports; the DOM gives element structure without a detector |
| DOM contrast | [axe-core](https://github.com/dequelabs/axe-core) | MPL-2.0 | CPU, in the page | WCAG 1.4.3 from the DOM; misses gradients and overlays |
| Contrast math | [wcag-contrast](https://github.com/tmcw/wcag-contrast) | BSD-2-Clause | CPU | Ratio from two colours, paired with pixel sampling |
| APCA | [apca-w3](https://github.com/Myndex/apca-w3) | Custom "Limited W3 License", web content only, constants may not be changed | CPU | Report only, since WCAG 3 has not adopted it |
| Clutter | [visual-clutter](https://github.com/kargaranamir/visual-clutter) | MIT | CPU | Feature Congestion map pooled per region; used in the [pilot](#pilot-on-the-round-2-g1-stills) |
| Metric suite | [AIM](https://github.com/aalto-ui/aim) | MIT | CPU | White space, grid quality, colour blindness; stale Python 3.7 stack, so lift metric code |
| UI saliency | UMSI++ weights from [UEyes](https://github.com/YueJiang-nj/UEyes-CHI2023) | No license on code or weights, so usage rights are unverified | CPU or GPU | Retrained on UI eye tracking |
| UI saliency | [SUM](https://github.com/Arhosseini77/SUM), UI condition | MIT | GPU | Needs Mamba CUDA kernels from a prebuilt wheel, because a source build is an uncapped `nvcc` compile |
| Natural-image saliency | [DeepGaze IIE](https://github.com/matthias-k/DeepGaze) | No LICENSE file | CPU or GPU | Baseline only; trained at 35 px per degree on photos |
| Scanpath | [EyeFormer](https://github.com/YueJiang-nj/EyeFormer-UIST2024) | No LICENSE file | GPU | Reading order; pinned to a 2021 PyTorch and CUDA stack |
| Local VLM | [Qwen3-VL-8B-Instruct](https://huggingface.co/Qwen/Qwen3-VL-8B-Instruct) | Apache-2.0 | GPU: 4.68 GiB Q4_K_M plus the 1.08 GiB F16 projector in [Qwen's GGUF repo](https://huggingface.co/Qwen/Qwen3-VL-8B-Instruct-GGUF/tree/main) | Extra cheap reader; does not close the perception gap |
| Local VLM | [Gemma 4 12B](https://huggingface.co/google/gemma-4-12B-it) | Apache-2.0 | GPU: 6.5 GiB QAT q4_0 plus a 0.16 GiB projector in [Google's GGUF repo](https://huggingface.co/google/gemma-4-12B-it-qat-q4_0-gguf/tree/main) | Same role |
| UI quality score | [UIClip](https://huggingface.co/biglab/uiclip_jitteredwebsites-2-224-paraphrased) | MIT weights | CPU | 224 px input, so panel crops only |
| Element detection | [OmniParser v2](https://huggingface.co/microsoft/OmniParser-v2.0) | Repo CC-BY-4.0, icon detector AGPL-3.0, caption model MIT | GPU | Not needed while the DOM is available |

To avoid: Llama 3.2 Vision, whose license withholds multimodal rights in the EU
and which the current llama.cpp and vLLM support lists omit; the
non-commercial Qwen2.5-VL-3B; and Ferret-UI, which is research-only and built
for mobile.

No step of the recommended method needs the GPU.

## 4. Co-evaluation with a private pipeline

I run an audit, brief, build and grade loop with model graders in a private
project, and its graders read spacing, hierarchy and style well. This section
describes its mechanisms in general terms and compares each with #383. The
project stays unnamed.

### How it works

- **Loop.** An audit sorts each unit of work into keep, polish or rebuild.
  A brief is written and reviewed independently, then a builder agent builds,
  a scout agent captures, and a fresh grader in its own context scores the
  result. The grader is never the agent that built it, and it reads the rendered
  pixels before the brief. A unit gets at most two fix rounds, each followed by
  a regrade of only the open criteria, and then the run stops and asks me.
  After the build loop, one independent reviewer checks the whole set of units, and
  I take the final look.
- **Rubric.** Ten criteria score 0, 1 or 2 against worded anchors, and the pass
  bar is a total floor with no zero allowed. Before any criterion is scored,
  the grader checks a short list of the owner's own rules, each pass or fail
  per frame with cited evidence, and any failure sends the work back whatever
  the scores. The grader must read pinned positive and negative example stills
  before grading, and when unsure between two scores it compares against them.
  A fix list names the element, its coordinate or zone and the frame. A
  perfect score is a prompt to re-check the fastest-scored criteria.
- **What the graders see.** A capture script renders the real output at 1920x1080 in
  a browser at device scale 1 and samples it at defined moments. Contact sheets
  of six frames are used only to choose which frames to open, and every frame
  scored is read at full size, with zoomed crops for detail. Code measures text
  geometry from the DOM: overlapping text boxes, text that leaves its surface,
  minimum text size. Its rules leave text size to a script and never to the
  grader's eye.
- **Pairwise gates.** For small promotional images, a change ships only when
  it wins 2 of 3 blind judges on three different models against what is live.
  The judges see each pair at full size and also in a mock at the size a viewer
  meets it, and legibility at that size is the first criterion. A web layout
  review gave critics blind options and showed the measured spacing and
  contrast only after they had ranked.
- **Evidence size.** In my experience with it, graders that read half-size
  evidence passed defects that a blind judge reading full-size stills caught,
  and moving the grading evidence back to full size was part of the fix.

### Compared with #383

| Mechanism | Private pipeline | #383 today | Carries over |
| --- | --- | --- | --- |
| Owner's words as rules | Owner's rules checked pass/fail before scores; a failure blocks | Owner sign-off at the end (Condition 5) and a timed `G1` look in Condition 1 | Yes. Turn my `G1` complaints into pass/fail rules checked first, such as one ticket number per card and the reply as the card's only action |
| Example anchors | Pinned positive and negative stills read before grading | Phase 1 cohort anchors scored blind as subjects, used for a median | Yes. Pin my failed round 2 `G1` stills, with my words, as negative anchors, and add a positive one when I pass a still |
| Measured geometry | Text overlap, text off its surface and size measured from the DOM; size never judged by eye | Automated gates on layout invariants and DOM payloads | Yes. Extend the gates to contrast, size, wraps and identifiers per card |
| Evidence size | Full size for finish, half size and sheets only to find frames | Stills capped at 1600 px, tall pages sliced | Partly. Full size for craft judging, and a deliberately reduced size for the glance tier |
| Delivery-size view | Judges also see the image at the size a viewer meets it, and legibility there ranks first | No reduced-size view | Yes, as the glance tier |
| Pairwise blind decision | 2 of 3 judges on three models against what is live | Absolute 1 to 5 scores with an in-round baseline | Yes for the visual-presentation questions, as a forced choice against the same-round baseline |
| Metrics after ranking | Critics see measured metrics only after ranking | Judges see no metrics | Keep judges blind to metrics. The scorer compares their region claims with the measured values instead |
| Builder and grader separation | Fresh grader, never the builder; pixels before the brief | Fresh delegated threads; the coordinator never judges | Already covered |
| Fix list with location | Element, coordinate and frame per fix | One sentence of image-cited evidence per score | Yes. Region marks give each finding a checkable location |
| Grader count | One grader per unit; three judges only on the image gate | Three families on both layers | No. Keep the three-family panel |
| Recovery limit | Two fix rounds, then ask the owner | Rounds run until the ship rule passes | Not needed for judging |

The private pipeline does not measure a glance either. Its graders judge craft
at full size, and its only reduced-size view is the mock for promotional
images. What carries
over is the discipline around the graders: the owner's words become rules,
anchors are pinned, and measurement happens in code.

## 5. Harnesses that make a model look like a person

### What resolution the model sees

- Claude models from 4.7 on take a 1920x1080 image without resizing it, at
  2,691 tokens, up to 2,576 px on the long edge
  ([Anthropic vision docs](https://platform.claude.com/docs/en/build-with-claude/vision)).
  The round 2 readers saw every pixel.
- Claude's computer-use tool does not downscale screenshots; it rejects an
  oversized image. Its `zoom` action, enabled by default, returns a region at
  full resolution ([Anthropic computer use docs](https://platform.claude.com/docs/en/agents-and-tools/tool-use/computer-use-tool)).
- For current OpenAI models such as `gpt-6-astra`, `detail: "low"` fits the
  image within 512 x 512 for "coarse image understanding"; on some older models
  `low` behaves differently
  ([OpenAI images and vision](https://developers.openai.com/api/docs/guides/images-vision)).
- Gemini's `media_resolution` caps image tokens at 280, 560, 1120 or 2240 for
  low, medium, high and ultra high
  ([Google media resolution](https://aistudio.google.com/docs/media-resolution)).

A glance tier therefore has to set the image size itself and turn off zoom.
Each vendor's low-detail setting is a different cap, so the tier sends
pre-scaled images to every seat rather than relying on vendor settings.

### Models driving the live board

- Playwright MCP works from the accessibility tree, "not pixel-based input",
  and its coordinate tools are opt-in with `--caps=vision`
  ([microsoft/playwright-mcp](https://github.com/microsoft/playwright-mcp)). An
  agent reading the accessibility tree gets every label as text, which skips
  perception entirely.
- OpenAI's computer-using agent reached 38.1% on OSWorld against 72.4% for
  people ([OpenAI, 2025](https://openai.com/index/computer-using-agent/)), and
  the best GPT-4 agent on WebArena reached 14.41% against 78.24%
  ([Zhou et al., 2023](https://arxiv.org/abs/2307.13854)). Both benchmarks
  measure success on multi-step tasks, which says little about how long a
  person takes to read one screen.
- In AgentA/B, 1,000 persona agents on a live shopping site matched the
  direction of a human A/B test but took about 6 actions per session against
  15.96 for people ([Lu et al., arXiv 2504.09723](https://arxiv.org/html/2504.09723v4)).
  LLM cognitive walkthroughs completed more tasks than people and found fewer
  failure points ([Zhong et al., arXiv 2512.03568](https://arxiv.org/abs/2512.03568)).

A browser-driving agent explores more efficiently than a person and fails for
different reasons, so its step counts do not stand in for my reading time. The
scripted Playwright capture in `fixture/run.sh` already measures step cost for
`Z5`.

### Timed and foveated viewing

- I found no paper that runs a five-second test on a model. The design closest
  to one is F-SUM's foveated views
  ([above](#where-model-perception-departs-from-a-persons)) or a
  low-resolution-first model that requests high-resolution regions under a
  token budget ([Foveated Reasoner, arXiv 2604.21079](https://arxiv.org/abs/2604.21079)).
- A two-step "see once, answer from memory" probe follows the five-second
  protocol: one context sees the capped still and writes a note of fixed
  length, and a fresh context answers from the note alone. That design is mine,
  drawn from these sources, and is untested.

### Multi-pass, region-cited critique

- Set-of-Mark overlays numbered marks on regions so the model can ground its
  answer to a mark
  ([Yang et al., arXiv 2310.11441](https://arxiv.org/abs/2310.11441)). On the
  board, the marks can come from DOM boxes, so each claim about a region is
  checkable against that region's measured values.
- A panel of smaller judges from distinct families beat a single large judge
  across six datasets, with less intra-model bias, at a seventh of the cost
  ([Verga et al., PoLL, arXiv 2404.18796](https://arxiv.org/abs/2404.18796)).
  LLM judges show position, verbosity and self-enhancement bias
  ([Zheng et al., NeurIPS 2023](https://arxiv.org/abs/2306.05685)), and
  self-preference grows with a model's ability to recognise its own output
  ([Panickssery et al., NeurIPS 2024](https://papers.nips.cc/paper_files/paper/2024/hash/7f1f0218e45f5414c79c0679633e47bc-Abstract-Conference.html)).

## Pilot on the round 2 G1 stills

I ran two small checks on the committed round 2 `G1` stills
(`fixture/iter1/round-2/g1/`, 1920x1080 dark) to see whether the cheapest
pieces work here. Both ran on the CPU and used no GPU.

**Clutter per region.** [`pilot/clutter.py`](pilot/clutter.py) computes
Feature Congestion over the whole still and pooled over four hand-drawn
regions, using visual-clutter 1.0.7. Each still took 40 to 60 seconds.
[`pilot/clutter.json`](pilot/clutter.json) holds the output, and
`python3 pilot/clutter.py <g1 folder> <scratch folder>` reproduces it, with
visual-clutter installed without its pinned dependencies. The scratch folder
receives the library's intermediate maps.

| Still | Whole still | Needs you | Initiatives | Issues in progress | PRs in progress |
| --- | --- | --- | --- | --- | --- |
| Dispatch | 3.66 | 4.90 | 2.74 | 4.22 | 3.70 |
| Workspace | 3.31 | 5.08 | 2.53 | 3.90 | 3.80 |

The Needs you band is the most congested region on both layouts, and more
congested on Workspace, where I could not finish. The whole-still score ranks
Dispatch as more cluttered, the opposite of my experience. Two stills and one
person establish no correlation, but they show why the metric has to be pooled
per region.

**Glance ladder.** I downscaled each still to 960, 640 and 480 px wide and gave
each of the six images to a fresh `claude-sonnet-5-5` reader in its own context,
with the `G1` question and an instruction to mark what it could not read
instead of guessing. [`pilot/glance-readers.json`](pilot/glance-readers.json)
holds the replies.

| Width | Dispatch | Workspace |
| --- | --- | --- |
| 960 (1/2) | 4 of 4 exact | 4 of 4 exact |
| 640 (1/3) | 3 of 4: named the `#59` card as `#64`, its PR number, and was unsure whether `#56` was `#65` | 4 of 4 exact, with small text flagged |
| 480 (1/4) | 4 cards found, no ticket number legible, invented PR numbers | 1 card listed, 3 unsure, invented numbers |

At one third scale the reader on Dispatch made the mistake I made, mixing the
ticket number with the PR number on the `#59` card. On Workspace it read every
card correctly, while I found Workspace harder. A size cap pushes model readers
off text recall, but on one run per still it does not order the layouts the way
I do, so it stays a diagnostic.

## Recommended method

The method keeps the #383 layers and adds a perception tier built from what
the sources say can measure a person. My timed look is the instrument for the
glance, code measures what slowed me, and a reduced-size model tier is reported
as a diagnostic. Each item below names the issue's proposal it keeps,
changes or replaces.

### 1. My timed look gates Condition 1 (keeps the issue's last item)

Model readers cannot stand in for it, because no source supports a model as a
proxy for a person's glance, and round 2 showed the gap directly.

- **Protocol.** It follows the first-click and SAGAT designs. I see each
  `G1` still full screen on my own monitor at 1:1, a timer runs from display to
  my last spoken answer, and the answer is scored against the `G1` ground truth
  as exact, partial or wrong. The round records the time, the scored answer, my
  confidence and my words. Monitor size and viewing distance are recorded once,
  so text size converts to degrees.
- **No memorised answers.** Each round uses a variant of the `G1` fixture
  whose ticket numbers and replies I have not seen, a different variant for
  each layout, and alternates which layout I see first. A look ends at a
  60-second cutoff, and a look I abandon or that reaches the cutoff counts as
  not exact.
- **Pairwise check.** When a round has a candidate and a baseline, I also
  pick which of the two `G1` stills was easier to read, in random order.
- **Gate.** Condition 1 fails unless my answer is exact on both layouts. Apart
  from the cutoff it is a readability check: the time is recorded, and the
  glance-speed threshold stays uncalibrated until I have passed a still and we
  have a number to hold.
- **Model `G1` readers at full resolution are dropped.** Round 2 showed them
  exact while I failed, so they carry no signal for this gate. The glance
  tier's 1/2 rung keeps a recall check on the same stills.

### 2. Measured perception checks in code (replaces the issue's metric item and widens it)

A Playwright pass over the candidate and the baseline records the following
on three stills per layout: the `G1` fixture at 1920x1080 and the Phase 2
landing at 1920x1080 and 1440x900. All of it is deterministic and replays with
the captures.

| Check | How | Initial use |
| --- | --- | --- |
| Text contrast | WCAG ratio from computed styles for every text node, plus pixel sampling inside each text box where axe returns incomplete | Gate at WCAG 1.4.3 now, since it is a published floor |
| Control and state contrast | WCAG 1.4.11 ratio of the visual cues needed to identify each control and its state against adjacent colours, for the controls SC 1.4.11 covers, which excludes inactive controls and unmodified user-agent styling | Report until the check is validated, then gate at the published 3:1 |
| APCA Lc | apca-w3 on the same pairs | Report only |
| Text size | Rendered x-height in px and in degrees at my recorded distance | Report against the 0.2° fluent-reading floor |
| Lines per Needs you card | Rendered line boxes of the prompt | Report |
| Identifiers per card | Distinct `#N`, `owner/repo#N` and `PR n/m` tokens in each card | Report; the `#17` card carries three |
| Characters before the action | Text length a reader passes before the card's reply control | Report |
| Text density per pane | Characters and text area per pane | Report |
| Clutter per region | Feature Congestion pooled over DOM-derived pane boxes | Report |

"Report" means the scorer records the value for both layouts and the baseline
in every round, against my failed round 2 stills as the reference. A reported
check becomes a gate once I pass a still and the values between that still and
the failed ones give a threshold. I set the threshold, the same way I set the
`G1` time.

### 3. Glance tier for model readers (replaces the issue's glance-tier option)

- **Images.** The candidate's `G1` still for each layout is scaled to 1/2,
  1/3 and 1/4 of its width by the packet builder, with zoom tools unavailable
  and each image in its own fresh context.
- **Questions.** Each rung asks the `G1` question and three layout questions
  that do not need the identifiers: how many decisions wait, which region holds
  them, and which control on a card is its action. These are scored against the
  ground truth.
- **Result.** The tier records the smallest rung at which each reader stays
  exact, per layout, as a legibility breakpoint.
- **Status.** It is a diagnostic in this recommendation. Even at the smallest
  rung, a reader can answer from what text it still recovers, so agreement
  with my looks would not show it measures perception. Making it a gate would
  need a probe that separates visual performance from text recall, and its own
  approval.

### 4. Visual-presentation questions with region marks (keeps the issue's item and adds marks)

- **Marks.** Layer 2 judges get each landing still twice, once as captured and
  once with Set-of-Mark labels on the panes and cards, drawn from DOM boxes.
- **Questions.** They answer the issue's questions: where the eye lands first,
  how dense each region is, which text is hard to look at, and what has to be
  read twice. Every answer cites mark ids.
- **Pairwise choice.** For each question, the judge also makes a forced choice
  between candidate and same-round baseline, and a candidate wins a question
  with 2 of 3 judges, as in the private pipeline's gate.
- **Check against measurement.** Judges do not see the measured values. The
  scorer records each region judgment beside that region's measured values,
  and flags a contradiction only for a directly verifiable claim, such as
  naming a region as holding the most text when another holds more.
- **Anchors.** My failed round 2 `G1` stills and my words are pinned in each
  judge packet as negative examples, de-identified like every other still. My
  complaints become pass/fail rules checked before scoring: one ticket number
  per card, the reply as the card's single action, a prompt that fits one line,
  and no reference the card does not explain.

### 5. Panel (changes the issue's seating)

- **Seats.** One seat per family on Layer 2 and the glance tier, each at
  xhigh effort: `claude-fable-5-2`, `gpt-6.2-astra` and `gemini-4-neon`. This
  drops `gemini-4-carbon`.
- **Why not two or three `gemini-4-neon` seats.** Repeated seats of one
  model add correlated votes and double that family's weight in the unweighted
  cross-family mean. PoLL's gain came from disjoint families.
- **Layer 1 keeps its seats.** Its baseline replies are copied from the
  committed calibration run. Changing the seats means rerunning the 12
  baseline readers in the same round, which costs 12 calls and loses
  comparison with rounds 1 and 2. The copy already mixes models: the
  calibration's Gemini baseline reader was `gemini-3.8-flash`, and rounds 1 and
  2 read the candidate with `gemini-4-neon`, so the Gemini candidate-baseline
  gap carries a model difference as well as a layout difference.
- **Manifest.** Every seat's exact model and effort goes in the round
  manifest, as the issue asks.
- **Limit.** Stronger seats should improve the judgment of craft. Nothing I
  found suggests they close the perception gap, which items 1 to 3 address.

### Not recommended now

- **A model driving the live board.** The sources show agents explore more
  efficiently than people and fail for other reasons, and an accessibility-tree
  agent reads every label as text. The scripted capture already measures step
  cost.
- **Saliency or scanpath models as a gate.** The UMSI++ weights carry no
  license, SUM needs CUDA kernels built for this machine, and no saliency model
  has been checked against my looks. Running UMSI++ against
  the UEyes maps is a reasonable later experiment, under the GPU policy.
- **A local VLM reader.** It adds a cheap seat, but it has the same
  typography blindness as the frontier seats.

## Cost per round

One round covers both layouts, a candidate and the same-round baseline.
Round 2 made 21 model calls: 12 Layer 1 candidate readers, 3 Layer 2 judges
and 6 full-resolution `G1` readers. The round reused the 12 baseline Layer 1
replies from the committed calibration run.

| Item | Model calls | Seats | Effort | Wall time | GPU |
| --- | --- | --- | --- | --- | --- |
| Layer 1, unchanged | 12 | 3 | high | as round 2 | none |
| Layer 2 with region marks, presentation questions and pairwise choices | 3 | 3 | xhigh | longer than round 2's Layer 2: a second copy of each landing still, longer replies and xhigh effort; not measured | none |
| Glance tier: 3 seats, 2 layouts, 3 rungs, candidate `G1` stills | 18 | 3 | xhigh | 3.5 to 9 s per call for `claude-sonnet-5-5` in the pilot; not measured for the xhigh seats | none |
| Model `G1` readers | 0, down from 6 | - | - | - | none |
| Measured checks | 0 | - | - | 8 to 12 minutes on the CPU run one after another, mostly Feature Congestion at 40 to 60 s for each of 12 stills | none |
| My timed look and pairwise pick | 0 | me | - | about 5 minutes of my time | none |

That is 33 model calls a round against 21 today. The glance calls are small:
a 1/2 rung still is about 700 image tokens on Claude, and the smaller rungs
fewer. The cost that grows is Layer 2 at xhigh effort, which I have not
measured. Building the `G1` fixture variants, the measured checks, the glance
packets and the region marks into `build_packets.py` and `score_calibration.py` is one-time work for
the second PR of #525, and the committed calibration run must still replay
with `--key` afterwards.

## GPU use

The pilot and the recommended method use no GPU. A later local model or
saliency experiment runs under the machine's GPU policy (`gpu-policy check`,
then `gpu-policy run`) and leaves the production inference servers alone.

## Limits

- The pilot is one reader, one run per still, on two stills, and I am one
  person. It shows the pieces run here. It does not validate them.
- Several sources are 2025 and 2026 arXiv preprints without peer review:
  UIGaze, MLLM as a UI Judge, F-SUM, the typography and small-text papers, and
  the search-page complexity study. Their numbers are stated as each paper
  reports them.
- The model results in the cited papers come from older models, such as
  Claude 3.5 Sonnet, GPT-4o and GPT-5.4. None of them tested the seats this
  recommendation names.
- ISA-101's test procedures are paywalled, and I have not read them.
