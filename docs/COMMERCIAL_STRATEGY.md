# Commercial strategy

This is a hypothesis document, not a forecast. Every number below is labelled as
an estimate or an assumption; none is measured demand. The product decision that
must not change: **the local application is free, and no user's own files are ever
held hostage.**

## 1. Free and paid boundary

**Free forever, no account:**

- Notes, folders, editor, Markdown fidelity, autosave.
- Local search, backlinks, graph, quick open.
- Local plugins, including WASM plugins.
- Import/export and backup.
- Local AI, when it exists (local model, no metered service).
- All future core accessibility and platform support.

**Paid services (optional):**

| Service | Why it can be paid | Marginal cost |
|---|---|---|
| Hosted encrypted sync | Convenience, relay, storage, version history | Storage + bandwidth + support |
| Extended version history | Retention beyond a free window | Storage |
| Publishing / static sites | Hosting, domains, build pipeline | Bandwidth + TLS + support |
| Teams | Identity, ACLs, admin, audit | Per-seat support + storage |
| Hosted AI | Inference cost the user chooses to outsource | Per-token, volatile |
| Priority support / migration | Human time | Labour |

**Never paid:** opening a local folder, editing a note, searching it, viewing
backlinks/graph, installing a local plugin, exporting data.

## 2. Pricing hypotheses

The user's proposal, with a critique:

| Plan | Proposed | Assessment |
|---|---|---|
| Personal | Free | Correct. This is the acquisition engine and the trust signal. |
| Pro | $39/year | Aggressive but viable. ~$3.25/month undercuts Obsidian Sync Standard ($48/yr) and Plus ($96/yr), Joplin Pro (~€57/yr), Anytype Pro ($96/yr). It must include enough storage/history to be credible: 10 GB and 12-month history is the minimum. |
| Teams | $8/user/month | ~$96/user/year. Below Notion Business ($240), AFFiNE Team ($120), Joplin Teams (~€80), Anytype Business (€240). Sustainable only if admin/ACL support is light; otherwise support cost eats the margin. |
| Founder | $79 one-time | Attractive for early cash, dangerous if it promises lifetime hosted service. Define it as a personal licence plus a fixed service term (e.g. 3 years of Pro), or "lifetime of the v1 product line, excluding hosted costs". |

**Recommended published shape:**

- **Helio Personal — $0.** Everything local, forever.
- **Helio Pro — $39/year or $4/month.** Hosted encrypted sync, 10 GB, 12-month
  version history, publishing discount. 14-day trial, 30-day refund.
- **Helio Teams — $8/user/month, annual.** Shared compendia, roles, admin,
  consolidated billing, 100 GB pooled. Minimum 3 seats.
- **Founder — $79 one-time, limited to the first 1,000.** Personal Pro features
  for 3 years, no auto-renewal, explicitly excludes unlimited hosted storage.
- **Self-host — free for personal use; $99/year per organisation for the relay
  packaging and support.** This is a licence to run, not a data fee.
- **Education/non-profit — 50% off Pro/Teams**, verified by email domain.

Do not add a "lifetime unlimited storage" tier at any price. Storage is the one
cost that never stops.

## 3. Unit economics (estimates)

Assumptions, stated so they can be challenged:

- 5 GB average sync storage per Pro user (10 GB cap, most use far less);
  3× write amplification for version history and snapshots.
- Object storage at $0.015/GB-month (Cloudflare R2-class; egress free) or
  $0.023/GB-month plus $0.09/GB egress (S3-class). Use the higher S3 number for
  conservatism.
- Relay compute: a small always-on service, $20–100/month at low volume; scales
  sub-linearly with users because sync is bursty.
- Payment: 2.9% + $0.30 per transaction (Stripe-class), plus ~5% for tax
  handling if using a merchant of record.
- Support: 0.25–0.5 hours per paying user per year at low volume; $30/hour
  loaded cost.
- Refund/chargeback allowance: 3%.

**Pro at $39/year, per user:**

| Line | Annual |
|---|---|
| Revenue | $39.00 |
| Payment + tax handling (~8%) | −$3.12 |
| Storage: 15 GB-month-equivalent × $0.023 × 12 | −$4.14 |
| Egress: 5 GB/year × $0.09 | −$0.45 |
| Relay compute share (10k users) | −$0.60 |
| Support (0.25 h × $30) | −$7.50 |
| Refunds/chargebacks (3%) | −$1.17 |
| **Contribution** | **≈ $22.02 (56%)** |

At 20,000 Pro users: ~$440k contribution before fixed costs and the founder's
time. At 1,000: ~$22k, which does not fund a full-time engineer. The business is
volume-dependent; price is not the lever, conversion and retention are.

**Teams at $96/user/year** has similar storage per seat but materially higher
support and admin cost. Model 1 hour/user/year until proven otherwise; that alone
is $30, leaving ~$50 contribution before identity/ACL infrastructure.

**Founder at $79 one-time** with 3 years of Pro service: revenue $79, service
cost ~$36 over three years (storage + support), contribution ~$43 one-time. It
front-loads cash but creates a cohort that never renews. Cap the number and the
term.

## 4. Fixed and semi-fixed costs

| Item | Annual estimate |
|---|---|
| Domain, DNS, email | $50–200 |
| Apple Developer Program | $99 |
| Google Play | $25 one-time |
| Windows code signing (OV/EV) | $200–500 |
| CI (public repo minutes) | $0–600 |
| Accounting/legal/tax filing | $1,000–3,000 |
| Security review (occasional) | $5,000–20,000 per engagement |
| Founder time | Opportunity cost; not a cash line but the real constraint |

A solo project can run the free product for under ~$1,000/year excluding the
founder's time. Adding hosted sync adds operational on-call, backups, and
incident response — the hidden cost is attention, not servers.

## 5. Revenue scenarios

Conversion assumptions: consumer productivity apps commonly see 1–4% free→paid;
we assume **2%** and test sensitivity. Blended revenue per paying user: $35/year
after discounts and refunds.

| Free active users | Paying (2%) | Annual revenue | Contribution (~56%) |
|---|---|---|---|
| 1,000 | 20 | $780 | ~$440 |
| 10,000 | 200 | $7,800 | ~$4,400 |
| 50,000 | 1,000 | $39,000 | ~$22,000 |
| 250,000 | 5,000 | $195,000 | ~$109,000 |
| 1,000,000 | 20,000 | $780,000 | ~$437,000 |

Teams and founder licences are upside, not the base case. At 1% converted the
figures halve; at 4% they double. The model is dominated by acquisition, not
price.

## 6. Acquisition

The realistic channels, in order of cost-effectiveness:

1. **Migration content and tools.** "Open your Obsidian vault unchanged" is a
   concrete, searchable promise. Publish honest benchmarks and a migration guide.
2. **Open source and the public repo.** The core is Apache-2.0; the audit trail,
   CI, and security posture are marketing for a trust-sensitive audience.
3. **Communities where the pain is discussed.** Obsidian forums, r/ObsidianMD,
   local-first/Privacy communities, HN. Participate as engineers, not as ads.
4. **Plugin developers.** A capability model and a real SDK attract the people who
   extend the incumbent; their plugins bring their users.
5. **Comparisons and reviews.** Dated, reproducible performance comparisons, not
   feature grids.

Avoid paid acquisition until conversion and retention are known; CAC will exceed
$39 in most paid channels for a $39 product.

## 7. Sustainability risks

| Risk | Severity | Mitigation |
|---|---|---|
| Sync data loss destroys trust | Existential | Finish P0 sync before charging; backups; status UI |
| Storage/egress costs outrun revenue | High | Caps, R2-class storage, version-history pruning, no unlimited tier |
| Support burden from plugin ecosystem | High | Clear boundaries; community support; no SLA on free |
| Platform fees and store rules | Medium | Direct sales first; stores later |
| Security incident in a plugin | High | Sandbox, signing, revocation, disclosure policy |
| Obsidian/Notion ship the same wedge | Medium | Speed + security + file ownership; keep shipping |
| Founder burnout / bus factor | High | Documentation, CI, narrow scope, no premature infra |
| AI inference costs | Medium | BYO key first; local models; no free hosted inference |
| Regulatory (GDPR, tax, DSA) | Medium | Data minimisation, EU hosting option, merchant of record |
| Price competition | Low–Medium | Do not compete on price alone; compete on trust and speed |

## 8. Go-to-market sequence

1. **Free alpha / design partners.** 20–50 users with real vaults; instrument
   nothing, ask directly. Fix data-loss and daily-use gaps.
2. **Public beta.** Open repo, signed desktop builds, documented limits, no
   billing. Measure retention by asking, not telemetry.
3. **Pro waitlist.** Offer hosted sync to alpha users at founder pricing; measure
   willingness to pay and support load.
4. **Pro launch.** Only after 90 days of sync without data loss and a tested
   restore path. Publish a status page and an incident process.
5. **Teams.** Only after at least 20 organisations ask for shared compendia and
   the ACL model is designed.
6. **Publishing/AI add-ons.** Only with measured demand and marginal-cost clarity.

## 9. What would change this strategy

- If conversion is below 1% at 50k users, the paid value is wrong — not the price.
- If support exceeds 1 hour per paying user per year, the product is too complex
  or the audience is wrong.
- If storage averages above 20 GB per Pro user, the cap or the price must change.
- If a competitor offers equivalent local performance and open files for free,
  the moat must move to plugins, sync trust, and migration — not features.

**Bottom line:** $39/year Pro and $8/user/month Teams are defensible prices, but
the business only works at meaningful scale or with a low-support, high-trust
niche. Build the free product first; charge for services with predictable costs;
never monetise the user's own files.
