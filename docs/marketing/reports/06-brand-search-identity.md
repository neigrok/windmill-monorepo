# 06 · Make Windmill findable in search and AI answers

Someone hears “Windmill” and wants the skill tree. Someone else asks an assistant which tools work with a personal training log. Both need a page that identifies the product, shows the job, and leads somewhere useful. Start with six canonical URLs on `windmill.works` — `/`, `/roadmap`, `/gym`, `/journal`, `/gallery` and `/connect.html`. Engineering owns public HTML and crawl checks. The founder owns the webmaster accounts and the weekly decision. Use existing tools at $0 incremental spend.

## Public-site inspection evidence

On November 12, 2026, all 11 URLs in the production sitemap returned HTTP 200 with their own canonical in the initial HTML. The other five URLs are the changelog, pricing, privacy, refunds and terms. Keep the pricing page out of campaign destinations until its claims about Echoes and Talk match the [enabled AI policy](../../foundation/ai-service.md). A nonexistent page returned 404. The gallery linked one listed tree, “Learn to sail.” Its title identified the tree, but its initial heading and structured data described the Windmill homepage. A reader that never executes JavaScript gets little evidence of what the tree teaches. Before expanding a public template library, make the heading, summary and first useful steps identify that particular **owner-listed** tree, then check its HTML and rendered page. [Live sitemap](https://windmill.works/sitemap.xml) · [Public example](https://windmill.works/t/t_9e407a96b5330ebe) · [Share-page renderer](https://github.com/neigrok/windmill-monorepo/blob/1780c92501de2a3894fee2aed021d0cc191c5d23/backend/products/roadmap/adapters/http/SharePageApi.cpp)

The November 17 public recheck found HTTP 200, each expected canonical and index/follow directives on
all six priority pages. The sitemap still listed 11 URLs; an unknown route returned 404/noindex. The
“Learn to sail” URL still had its own title and canonical but the homepage heading “Three tools. One
account.” and homepage WebPage/FAQ structured data. Repair that mismatch before using it as an indexed
resource. These HTTP checks do not update the provider coverage results below.

The November 17 robots response allowed ordinary search and named training crawlers it blocks. OAI-SearchBot and Claude-SearchBot had no named block in that response. Keep the training choice intact. Check the served robots file and provider crawl diagnostics after CDN changes. A successful request from a laptop tests reachability only. Keep account pages, unlisted share URLs, workouts, journal pages, OAuth endpoints and private identifiers out of all submission lists. [Live robots file](https://windmill.works/robots.txt) · [OpenAI crawlers](https://developers.openai.com/api/docs/bots) · [Anthropic crawlers](https://support.claude.com/en/articles/8896518-does-anthropic-crawl-data-from-the-web-and-how-can-site-owners-block-the-crawler)

## Submission and coverage on November 12, 2026

Google verified the HTTPS URL-prefix property, processed `/sitemap.xml` successfully and reported **11 discovered pages**. Inspection of the six priority URLs confirmed the homepage was indexed. Roadmap initially showed as unknown. Gym, Journal, the gallery and Connect showed as discovered and awaiting indexing. Google accepted individual requests for all five into its priority crawl queue. [Search Console sitemaps](https://search.google.com/search-console/sitemaps?resource_id=https%3A%2F%2Fwindmill.works%2F)

Bing verified the property independently. Its Sitemaps report showed **Success** and **11 URLs discovered**. Its six URL inspections showed zero indexed. The homepage had a prior DNS fetch failure in the index report. Bing's live test fetched the homepage and reported that it could be indexed. The other five priority pages initially showed as unknown. Bing recorded direct indexing requests for the homepage, Roadmap, Gym, Journal and Gallery. [Bing sitemaps](https://www.bing.com/webmasters/sitemaps?siteUrl=https%3A%2F%2Fwindmill.works%2F) · [URL Inspection](https://www.bing.com/webmasters/help/url-inspection-55a30305)

IndexNow received the changed `/connect.html` URL with HTTP **202** after the deployed proof returned HTTP 200 with its expected content. The protocol treats 202 as acceptance pending key validation. [IndexNow responses](https://www.indexnow.org/documentation)

## Coverage read on November 21, 2026

Google's Page indexing report, last updated November 16, lists **6 indexed pages**: `/`, `/roadmap`, `/gym`, `/journal`, `/gallery` and `/connect.html`, each last crawled on November 12. It lists **5 pages as discovered and not indexed**, never crawled: the changelog, pricing, privacy, refunds and terms. The overview shows no web search click from November 11 to 19. Google's chosen canonical for each page was not read.

Bing's Site Explorer shows no indexed page for the site. Its Sitemaps report shows `/sitemap.xml` submitted and crawled on November 12 with **Success** and **11 URLs discovered**. Its home report shows no click and no impression from November 14 to 19. Bing's per-page URL Inspection was not rerun.

Both consoles were read through the owner's signed-in browser. Reinspect on **December 10**, the 28-day check from submission, and record actual inspection dates, index coverage and exclusion reasons. This provider schedule is independent of launch timing.

## Submit and verify

1. **Google.** In the site's authorized Search Console property, submit `https://windmill.works/sitemap.xml` in Sitemaps. If ownership is missing, the founder verifies the URL-prefix property or the domain in the intended business account. Inspect the six priority URLs. Save the indexed verdict, Google-selected canonical and last crawl where available. Use the live test to diagnose a failed fetch. Request indexing for a few new or corrected pages. Google reserves its Indexing API for eligible job and livestream pages. [Request a crawl](https://developers.google.com/search/docs/crawling-indexing/ask-google-to-recrawl) · [Indexing API scope](https://developers.google.com/search/apis/indexing-api/v3/using-api)
2. **Bing.** Import a verified Search Console site into Bing Webmaster Tools, or verify the site there using its offered file, tag or DNS record. Check Sitemaps for the same URL and submit it if absent. Use URL Inspection on the same six pages and save each returned index status. [Bing verification](https://www.bing.com/webmasters/help/add-and-verify-site-12184f8b) · [Bing sitemap guide](https://www.bing.com/webmasters/help/sitemaps-3b5cf6ed)
3. **IndexNow.** For an added, materially changed or removed public page, verify the same-host proof and send the changed canonical to a participating endpoint. Keep the date, URL and response code. A 200 acknowledges receipt. A 202 leaves key validation pending. Use webmaster inspection for a subsequent index verdict. The XML sitemap covers unchanged inventory. An older web workflow or a restore from a bare release artifact can remove the deployed proof. Recheck the proof over HTTPS and run the current main Web Deploy to restore it before sending another change. The operator can obtain the current key from the deployed web root over the private operations channel. Keep the key and its path out of tickets, docs and logs. [IndexNow protocol](https://www.indexnow.org/documentation) · [Submission FAQ](https://www.indexnow.org/faq)
4. **Each Monday.** For each engine record the date, sitemap processing result, priority URLs indexed out of six, URLs still unknown and the stated reason for each exclusion. Recheck seven and 28 days after submission. If a priority URL is still excluded, open its reported reason before publishing another page affected by the same defect. Resolve fetch failures, unexpected canonicals or missing page text first. Record the evidence in the marketing tree. A `site:` query and a sitemap receipt do not establish index coverage. [Google URL Inspection](https://support.google.com/webmasters/answer/9012289)

## Two foundation resources

| Reader's question | Evidence to publish | Destination and decision |
|---|---|---|
| “How do I turn a project checklist into a skill tree?” | Show three connected steps from Windmill's own “Ship v1” starter. Explain why writing the one-sentence promise unlocks cutting scope. Include readable step text beside the example. | Send readers to open the starter via Roadmap. Start with one original example, then stage the distinct resources in the [six-topic inventory](17-distribution-and-editorial.md#six-topic-inventory). Publication does not wait for a pilot return threshold. [Starter source](../../../packages/api-contract/roadmap/quests/roster.json) · [Roadmap](https://windmill.works/roadmap) |
| “Can my assistant read my roadmap or training log?” | Make the discovery page say **Windmill Roadmap & Gym**. Show one synthetic read, the requested product permission, the result a person can check, and how to disconnect. | Send readers to the existing Connect instructions. Count successful first reads among people who try the setup. [Connect](https://windmill.works/connect.html) · [Agent distribution plan](12-directories-and-show-hn.md) |

The founder can use AI to draft a transcript from an original demo. Verify every step on the named surface and publish the specific example users struggled to find. New page layouts follow the project's design approval process. [Google guidance for AI-assisted content](https://developers.google.com/search/docs/fundamentals/using-gen-ai-content)

## Check AI discovery in 20 minutes a week

Run three fixed questions in fresh sessions on two available search-enabled surfaces, using the same language and market. Log date, surface, whether it cited `windmill.works`, destination, and whether the product description was accurate. Use synthetic questions only.

- Branded — “Where can I try Windmill Roadmap and see a skill tree?”
- Unbranded — “What tool lets me turn a project checklist into a skill tree with prerequisites?”
- Negative control — “Which Windmill runs developer workflows?” A citation to the self-growth app here is a wrong match.

One wrong-domain answer gives the founder a specific page to clarify. Compare the same questions after the corrected page is indexed. These samples diagnose confusion. For actual exposure use Google's generative AI impressions when its report is available and Bing's citations for supported AI experiences. Report organic clicks, attributable product actions and unknown-source actions in separate columns. Low volume can leave a report unavailable. Google AI features use normal indexing and snippet eligibility and require no special AI file or markup. [Google AI eligibility](https://developers.google.com/search/docs/appearance/ai-features) · [Google generative AI report](https://support.google.com/webmasters/answer/16984139?hl=en) · [Bing AI Performance](https://blogs.bing.com/webmaster/2026/2/Introducing-AI-Performance-in-Bing-Webmaster-Tools-Public-Preview/)
