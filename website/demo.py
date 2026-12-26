#!/usr/bin/env python3
"""Makes a list of invented plugins in .demo, to see the plugin pages full
before the real list is: `PLUGINS=demo mise run website-dev`. They take the
way real ones do, from a folder with a plugin.toml. Never deployed: every
page made of them says so, and pages.yml names the real list."""

import hashlib
import html
import json
import shutil
import subprocess
import sys
import tempfile
from datetime import date, timedelta
from pathlib import Path

ROOT = Path(__file__).resolve().parent
DEMO = ROOT / ".demo"

# id | name | description | categories | author | rights | hosts and more
# then what it adds, what a picture of it shows, and its icon.
# In a picture: `# heading`, `= buttons`, `% progress|0.6`, `! table|head`,
# `| table|row`, and rows as `sign title | detail`, by g(ood) b(ad)
# w(arning) y (busy) q(uiet).
PLUGINS = r"""
pull-requests | Pull requests | Shows a project's pull requests and their checks, and merges them | git services | floon | workspace.read | net:api.github.com
+ panel:Pulls command:Open on the web… setting:Access token
# Waits for you
g #214 Discount codes | 6 checks passed
y #212 Faster cart page | 4 of 6 checks
b #209 Update payments | lint failed
# Yours
g #211 Delivery options | approved by jo
q #207 Dark mode | draft
= Refresh,Merge #214
@ <path d="M14 15v18M34 33V22a6 6 0 0 0-6-6h-5" stroke="#7C5CFF" stroke-width="4" fill="none" stroke-linecap="round"/><path d="m27 10-6 6 6 6" stroke="#7C5CFF" stroke-width="4" fill="none" stroke-linecap="round" stroke-linejoin="round"/><circle cx="14" cy="11" r="5" fill="#A893FF"/><circle cx="14" cy="37" r="5" fill="#A893FF"/><circle cx="34" cy="37" r="5" fill="#FF7A5C"/>

task-board | Task board | Keeps a project's tasks, and hands them to agents | productivity agents | floon | workspace agents.read |
+ page:Tasks command:Add a task…
! To do|With an agent|Done
| Gift cards|y Discount codes|g Cart totals
| Order export|y Rate limit|g Login page
| Search by brand|w Delivery options|g New logo
| Empty states||g Fix flaky test
= Add a task…,Hand to Claude Code
@ <rect x="6" y="9" width="10" height="30" rx="4" fill="#FF8A6B"/><rect x="19" y="9" width="10" height="21" rx="4" fill="#FFB84D"/><rect x="32" y="9" width="10" height="13" rx="4" fill="#4CC38A"/>

test-runner | Test runner | Runs a project's tests after an agent's turn, and sends it what failed | testing agents | floon | workspace.read agents | full
+ command:Run the tests setting:Tests setting:After each turn setting:Tries
# shop · 1 failed
b applies a code twice | cart.test.ts:48
g keeps the total | cart.test.ts
g refuses an old code | cart.test.ts
g ships for free over 50 | shipping.test.ts
% Second try, sent to Claude Code|0.7
= Run again,Stop
@ <path d="M19 6h10M21 6v13L10 37a4 4 0 0 0 3.500 6h21a4 4 0 0 0 3.500-6L27 19V6" fill="#D7F5E6" stroke="#1FA971" stroke-width="3.500" stroke-linecap="round" stroke-linejoin="round"/><path d="M15 31h18l5 8a3 3 0 0 1-3 4H13a3 3 0 0 1-3-4z" fill="#1FA971"/><circle cx="21" cy="36" r="2" fill="#fff"/><circle cx="28" cy="34" r="1.500" fill="#fff"/>

ci-watch | CI watch | Marks a project when a check fails, and hands the log to your agent | git notifications | Mara Lind | workspace.read agents | net:api.github.com
+ panel:Checks command:Send the failure to the agent setting:Access token
# main · last run
g lint | 21s
g types | 34s
b test (macos) | cart.test.ts:48
g test (linux) | 1m 12s
y deploy preview | running
= Send to agent,Run again
@ <circle cx="24" cy="24" r="18" fill="#E4F0FF"/><path d="M24 6a18 18 0 0 1 18 18" stroke="#2F7DF6" stroke-width="5" fill="none" stroke-linecap="round"/><path d="m16 24.500 5.500 5.500L33 18.500" stroke="#2F7DF6" stroke-width="5" fill="none" stroke-linecap="round" stroke-linejoin="round"/>

second-opinion | Second opinion | Has another agent review what the first one changed, before you do | agents git | Teo Brandt | agents git.read |
+ panel:Review command:Ask for a review setting:Who reviews
# Codex on Claude Code's change
b The old code stays valid | total.ts:31
w No test for an empty cart | cart.ts:88
g Names are clear | 4 files
g No secrets in it | 4 files
= Send both to Claude Code,Dismiss
@ <path d="M6 14a6 6 0 0 1 6-6h14a6 6 0 0 1 6 6v7a6 6 0 0 1-6 6H16l-7 6v-7a6 6 0 0 1-3-5z" fill="#FF8A6B"/><path d="M42 24v8a5 5 0 0 1-3 4.600V42l-6-5h-9a5 5 0 0 1-5-5" fill="none" stroke="#3B3F4A" stroke-width="3.500" stroke-linecap="round" stroke-linejoin="round"/>

night-shift | Night shift | Works through a list of tasks with your agents while you sleep | agents productivity | Ida Sommer | workspace agents |
+ page:Night shift command:Add to tonight setting:Start at setting:At once
! Tonight|Agent|How it went
| Upgrade the router|Claude Code|g done, 14 tests pass
| Translate the emails|Codex|g done
| Remove the old API|Claude Code|y 32 of 58 files
| Write the handbook|Antigravity|q next
| Compress the images|OpenCode|q next
% 2 of 5 done|0.4
@ <path d="M39 29.500A17 17 0 1 1 20 8a13.500 13.500 0 0 0 19 21.500Z" fill="#4B4E9B"/><path d="m34 8 1.500 4 4 1.500-4 1.500-1.500 4-1.500-4-4-1.500 4-1.500z" fill="#FFC75A"/>

token-meter | Token meter | What your agents used today, by project and by agent | agents productivity | Noor Haddad | workspace.read agents.read |
+ panel:Usage setting:Warn above
! Project|Agent|Tokens
| shop|Claude Code|1.8M
| api|Codex|640k
| docs|OpenCode|212k
| dotfiles|Claude Code|38k
% 2.7M of 5M today|0.54
@ <path d="M8 33a17 17 0 1 1 32 0" fill="none" stroke="#FFD9CC" stroke-width="7" stroke-linecap="round"/><path d="M8 33a17 17 0 0 1 21-21.500" fill="none" stroke="#FF7A5C" stroke-width="7" stroke-linecap="round"/><path d="m24 31 7-9" stroke="#2A2D35" stroke-width="4" stroke-linecap="round"/><circle cx="24" cy="31" r="4" fill="#2A2D35"/>

container-deck | Container deck | Starts, stops and reads the logs of a project's containers | services | Kaj Vester | workspace |
+ panel:Containers command:Start all command:Show the log
# shop
g web | up 3 hours · :3001
g database | up 3 hours · :5432
b mailer | exited (1)
q worker | stopped
= Start all,Stop all
@ <path d="M24 5 41 14v20l-17 9L7 34V14z" fill="#CFE6FF"/><path d="m7 14 17 9 17-9M24 23v20" stroke="#1E78D6" stroke-width="3.500" stroke-linejoin="round" fill="none"/><path d="M24 5 41 14v20l-17 9L7 34V14z" stroke="#1E78D6" stroke-width="3.500" stroke-linejoin="round" fill="none"/>

schema-map | Schema map | Shows how a database's tables hang together | databases | Elif Arslan | workspace.read databases.read |
+ page:Schema command:Copy as text
! Table|Points to|Rows
| orders|customers, addresses|18,204
| order_lines|orders, products|51,770
| products|categories|1,312
| discount_codes|products|46
| customers||9,871
= Copy as text
@ <rect x="5" y="7" width="16" height="13" rx="4" fill="#5B5BD6"/><rect x="27" y="17" width="16" height="13" rx="4" fill="#8E8CF0"/><rect x="8" y="30" width="16" height="12" rx="4" fill="#BDBBFA"/><path d="M21 13h7a4 4 0 0 1 4 4M27 25h-6a5 5 0 0 0-5 5" fill="none" stroke="#2F2E7A" stroke-width="3"/>

desk-lamp | Desk lamp | Turns your lamp orange when an agent needs you, green when it is done | notifications appearance | Pim de Wit | agents.read | net:192.168.1.40
+ command:Try the light setting:Lamp setting:Bridge key
# Lamp on the desk
w Orange | an agent needs you
g Green | done, for a minute
q Off | nothing to say
= Try the light
@ <path d="m16 10 14-5 9 13-19 7z" fill="#FFB84D"/><path d="M20 17 12 29l8 12" fill="none" stroke="#3B3F4A" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 42h18" stroke="#3B3F4A" stroke-width="4" stroke-linecap="round"/><path d="m31 26 3 6M37 23l5 5" stroke="#FFB84D" stroke-width="3" stroke-linecap="round"/>

chat-ping | Chat ping | Posts to your team's channel when an agent is done or needs you | notifications services | Lena Fuchs | workspace.read agents.read | net:hooks.slack.com
+ command:Post now setting:Webhook setting:Channel
# Posted today
g shop: Discount codes is done | 11:42
w api: needs you | 11:20
g docs: Handbook is done | 10:03
= Post now
@ <path d="M8 11a5 5 0 0 1 5-5h22a5 5 0 0 1 5 5v16a5 5 0 0 1-5 5H22l-9 9v-9a5 5 0 0 1-5-5z" fill="#E0457B"/><circle cx="17" cy="19" r="2.500" fill="#fff"/><circle cx="24" cy="19" r="2.500" fill="#fff"/><circle cx="31" cy="19" r="2.500" fill="#fff"/>

phone-push | Phone push | Sends a push through your own ntfy server | notifications | Jonas Ek | agents.read | net:ntfy.example.com
+ setting:Topic setting:Access token
# Sent
g Needs you | 12:01
g Done after 4 min | 11:48
q Quiet hours | 22:00 to 07:00
@ <rect x="13" y="4" width="22" height="40" rx="6" fill="#2A2D35"/><rect x="16" y="9" width="16" height="27" rx="2" fill="#7FE0B8"/><path d="M24 14a5 5 0 0 0-5 5v4l-1.500 3h13L29 23v-4a5 5 0 0 0-5-5Zm-2 13.500a2 2 0 0 0 4 0" fill="#12634A"/>

issue-tray | Issue tray | Your open issues in a panel, and a tab with an agent for each | services productivity | Sana Qureshi | workspace | net:api.linear.app
+ panel:Issues command:New issue… setting:Access token setting:Team
# This week
w SHOP-88 Codes for resellers | high
q SHOP-91 Print invoices | medium
q SHOP-93 Sort by price | low
y SHOP-85 Discount codes | in progress
= Start with an agent,New issue…
@ <path d="M7 27 12 9h24l5 18v9a4 4 0 0 1-4 4H11a4 4 0 0 1-4-4z" fill="#DAD7FF"/><path d="M7 27h10l2 5h10l2-5h10v9a4 4 0 0 1-4 4H11a4 4 0 0 1-4-4z" fill="#6A5CF0"/><path d="M18 16h12M17 21h14" stroke="#6A5CF0" stroke-width="3" stroke-linecap="round"/>

error-inbox | Error inbox | New errors of your live site, one keypress away from an agent | services agents | Rui Tavares | workspace agents | net:sentry.io
+ panel:Errors command:Hand to an agent setting:Access token
# Last hour
b TypeError in cart.ts:88 | 41 times
b Timeout on /checkout | 12 times
w Slow query in orders | 6 times
g Missing image | solved
= Hand to an agent,Solve
@ <path d="M20.500 8a4 4 0 0 1 7 0l14 25a4 4 0 0 1-3.500 6H10a4 4 0 0 1-3.500-6z" fill="#E5484D"/><path d="M24 17v9" stroke="#fff" stroke-width="4" stroke-linecap="round"/><circle cx="24" cy="32.500" r="2.500" fill="#fff"/>

branch-gardener | Branch gardener | Finds branches nobody needs any more, and removes them with you | git | Hanne Moe | workspace.read git |
+ panel:Branches command:Tidy up…
# Merged
g fix/cart-total | 3 weeks ago
g feature/login | 5 weeks ago
# Nobody touched them
w try/new-search | 4 months ago
w old/api-v1 | 1 year ago
= Remove merged…
@ <path d="M24 43V21" stroke="#8A5A3C" stroke-width="4" stroke-linecap="round"/><path d="M24 25C12 25 8 17 8 8c10 0 16 5 16 17Z" fill="#4CC38A"/><path d="M24 31c0-9 5-14 16-14 0 9-5 14-16 14Z" fill="#1FA971"/>

commit-coach | Commit coach | Suggests a message from what you staged, in your project's style | git agents | Bo Larsson | git agents |
+ command:Suggest a message setting:Style
# Suggested
g Cart: accept a discount code | in your style
q Add discount codes to the cart | shorter
q feat(cart): discount codes | conventional
= Use the first,Ask again
@ <circle cx="24" cy="24" r="9" fill="#FF7A5C"/><path d="M4 24h11M33 24h11" stroke="#3B3F4A" stroke-width="4" stroke-linecap="round"/><path d="m20 24 3 3 5.500-6" stroke="#fff" stroke-width="3" fill="none" stroke-linecap="round" stroke-linejoin="round"/>

changelog-writer | Changelog writer | Turns the commits since your last release into notes people can read | git productivity | Aiko Mori | git.read agents |
+ page:Release notes command:Write the notes
# Since v1.8.0 · 23 commits
g Discount codes in the cart | new
g Delivery options | new
q The cart loads twice as fast | better
q Totals round as they should | fixed
= Copy as Markdown,Write again
@ <path d="M12 6h18l8 8v24a4 4 0 0 1-4 4H12a4 4 0 0 1-4-4V10a4 4 0 0 1 4-4Z" fill="#FFF0C9" stroke="#E0A100" stroke-width="3"/><path d="M16 20h14M16 27h14M16 34h8" stroke="#E0A100" stroke-width="3.500" stroke-linecap="round"/>

slow-queries | Slow queries | Lists the queries your database waits for, with a plan for each | databases | Tomasz Zielny | databases.read |
+ panel:Queries command:Explain it setting:Slower than
! Query|Times|Average
| select … from orders|1,204|b 840 ms
| select … from order_lines|611|w 220 ms
| update products set …|88|w 190 ms
| select … from customers|3,018|g 12 ms
= Explain it,Reset
@ <ellipse cx="22" cy="11" rx="15" ry="6" fill="#5AA9FF"/><path d="M7 11v20c0 3.300 6.700 6 15 6V17C13.700 17 7 14.300 7 11Z" fill="#2F7DF6"/><path d="M37 11v9a11 11 0 0 0-15 8V17c8.300 0 15-2.700 15-6Z" fill="#1C5FCB"/><circle cx="34" cy="32" r="10" fill="#FFB84D"/><path d="M34 26.500V32l4 2.500" stroke="#5A3A00" stroke-width="3" fill="none" stroke-linecap="round" stroke-linejoin="round"/>

cache-peek | Cache peek | Browses the keys of a Redis server and what is in them | databases services | Kofi Boateng | workspace.read | net:localhost:6379
+ panel:Keys command:Find a key… setting:Address
# 2,184 keys
q session:8f2c | expires in 28 min
q cart:1043 | 6 fields
q rate:api:10.0.0.4 | 48
w queue:mail | 312 waiting
= Find a key…,Show 50 more
@ <path d="m24 6 18 8-18 8-18-8z" fill="#E5484D"/><path d="m6 23 18 8 18-8M6 32l18 8 18-8" stroke="#E5484D" stroke-width="4" fill="none" stroke-linejoin="round" stroke-linecap="round"/>

port-watch | Port watch | Which ports are taken, and by which tab | services | Ylva Berg | workspace.read terminals.read |
+ panel:Ports command:Free a port…
! Port|Program|Tab
| 3001|node|shop · 3 shell
| 5432|postgres|
| 8080|php|api · 2 server
| 9229|node (debug)|shop · 3 shell
@ <circle cx="24" cy="24" r="18" fill="#D6F3F0"/><circle cx="24" cy="24" r="18" fill="none" stroke="#0E9C8F" stroke-width="3.500"/><circle cx="24" cy="24" r="8" fill="#0E9C8F"/><path d="M24 6v10M24 32v10M6 24h10M32 24h10" stroke="#0E9C8F" stroke-width="3.500"/>

env-check | Env check | Says which settings your .env misses, compared with the example | files | Priya Nair | files.read | read:projects
+ command:Compare
# shop
b MAIL_TOKEN | missing
w DATABASE_URL | same as the example
g SESSION_KEY | set
g SITE_URL | set
= Compare again
@ <rect x="7" y="8" width="34" height="32" rx="8" fill="#2A2D35"/><path d="M14 18h4M14 24h4M14 30h4" stroke="#FFB84D" stroke-width="3.500" stroke-linecap="round"/><path d="M23 18h11M23 24h7M23 30h9" stroke="#8C93A1" stroke-width="3.500" stroke-linecap="round"/>

todo-radar | TODO radar | Collects every TODO of a project, the oldest first | files productivity | Oskar Blom | workspace.read files.read | read:projects
+ panel:TODOs command:Give it to an agent setting:Words
# 14 in shop
w Round after the discount | total.ts:31 · 2 years
q Remove when the API is new | api.ts:12 · 8 months
q Better words here | mail.ts:77 · 3 months
q Try without a loop | search.ts:40 · 9 days
= Give it to an agent
@ <circle cx="24" cy="24" r="18" fill="#123F35"/><circle cx="24" cy="24" r="11" fill="none" stroke="#3FBF8F" stroke-width="2"/><path d="M24 24 37 12A18 18 0 0 0 24 6Z" fill="#3FBF8F"/><circle cx="31" cy="29" r="3" fill="#FFC75A"/><circle cx="17" cy="19" r="2" fill="#FFC75A"/>

big-files | Big files | What takes the room in a project, before it lands in git | files git | Mei Tanaka | files.read git.read | read:projects
+ panel:Sizes setting:Larger than
! File|Size|In git
| public/hero.png|8.4 MB|w new
| data/export.csv|3.1 MB|g ignored
| dist/app.js|1.9 MB|g ignored
| docs/handbook.pdf|1.2 MB|yes
@ <path d="M6 13a4 4 0 0 1 4-4h9l4 5h15a4 4 0 0 1 4 4v17a4 4 0 0 1-4 4H10a4 4 0 0 1-4-4z" fill="#FFB84D"/><path d="M14 32V24M22 32V19M30 32v-5" stroke="#7A4A00" stroke-width="4" stroke-linecap="round"/>

coverage-map | Coverage map | Shows which files your tests never reach | testing files | Dario Conti | workspace.read files.read | read:projects
+ page:Coverage command:Measure again
! File|Lines|Reached
| src/cart/total.ts|64|g 98%
| src/cart/discounts.ts|41|g 91%
| src/checkout/pay.ts|120|w 54%
| src/lib/mail.ts|88|b 12%
% 74% in all|0.74
@ <rect x="6" y="6" width="16" height="16" rx="5" fill="#1FA971"/><rect x="26" y="6" width="16" height="16" rx="5" fill="#8FDDB9"/><rect x="6" y="26" width="16" height="16" rx="5" fill="#8FDDB9"/><rect x="26" y="26" width="16" height="16" rx="5" fill="#FFC2B3"/>

flaky-finder | Flaky finder | Runs new tests twenty times, and names those that pass only sometimes | testing | Greta Holm | workspace | full
+ command:Find flaky tests setting:Times
# 20 runs
b joins twice at once | failed 3 of 20
w sends the mail | failed 1 of 20
g applies a code | 20 of 20
g keeps the total | 20 of 20
% Run 20 of 20|1
@ <rect x="7" y="7" width="34" height="34" rx="9" fill="#FF7A5C"/><circle cx="16" cy="16" r="3.500" fill="#fff"/><circle cx="32" cy="16" r="3.500" fill="#fff"/><circle cx="24" cy="24" r="3.500" fill="#fff"/><circle cx="16" cy="32" r="3.500" fill="#fff"/><circle cx="32" cy="32" r="3.500" fill="#fff"/>

deploy-button | Deploy button | Puts a project online from its menu, and watches it until it is up | services | Nils Aalto | workspace | full
+ command:Deploy… setting:Command setting:Ask before
# shop to production
g Built | 41s
g Tested | 1m 12s
y Uploading | 212 of 340 files
q Checks that it is up | next
% Going up|0.62
@ <path d="M24 4c8 5 11 13 9 24H15C13 17 16 9 24 4Z" fill="#E9ECF5" stroke="#3B3F4A" stroke-width="3"/><circle cx="24" cy="17" r="4" fill="#2F7DF6"/><path d="m15 22-7 8 7 2M33 22l7 8-7 2" fill="#FF7A5C"/><path d="M20 33c0 5 4 10 4 10s4-5 4-10z" fill="#FFB84D"/>

standup | Standup | Writes what you did yesterday, from your commits and agents | productivity agents | Clara Voss | git.read agents.read |
+ page:Standup command:Copy it
# Yesterday
g Discount codes, up to the cart | shop
g Limit for the public API | api
# Today
q Delivery options | waits for jo
w The macOS test fails | needs a look
= Copy it
@ <circle cx="24" cy="24" r="8" fill="#FFB84D"/><path d="M24 5v5M24 38v5M5 24h5M38 24h5M10.500 10.500l3.500 3.500M34 34l3.500 3.500M37.500 10.500 34 14M14 34l-3.500 3.500" stroke="#FF8A3D" stroke-width="4" stroke-linecap="round"/>

prompt-shelf | Prompt shelf | Keeps the prompts you use again and again, one key away | agents productivity | Emre Yildiz | agents |
+ panel:Prompts command:Keep this prompt…
# Yours
q Review this like a stranger | used 41 times
q Write the test first | used 28 times
q Explain it to a new colleague | used 12 times
# This project
q Follow docs/style.md | shop
= Send,Keep a new one…
@ <path d="M7 38h34" stroke="#8A5A3C" stroke-width="4" stroke-linecap="round"/><rect x="9" y="12" width="8" height="24" rx="2.500" fill="#E0457B"/><rect x="19" y="8" width="8" height="28" rx="2.500" fill="#5B5BD6"/><path d="m30 13 7-2 6 23-7 2z" fill="#4CC38A"/>

focus-timer | Focus timer | Twenty-five minutes for you, and what your agents say waits | productivity notifications | Sofia Rinaldi | agents.read |
+ command:Start setting:Minutes
# Until 14:25
% 16 minutes left|0.36
w 2 agents wait | they still will in 16 minutes
= Stop,Five more minutes
@ <circle cx="24" cy="27" r="16" fill="#FF6B5A"/><path d="M24 11c0-4 3-7 8-7 0 4-3 7-8 7ZM24 11c-2-3-6-4-10-3 1 3 5 5 10 3Z" fill="#1FA971"/><path d="M24 18v9l6 4" stroke="#fff" stroke-width="3.500" fill="none" stroke-linecap="round" stroke-linejoin="round"/>

license-check | License check | Lists the licenses of what you use, and those that do not fit yours | files services | Ben Achterberg | files.read | net:registry.npmjs.org read:projects
+ page:Licenses command:Check
! Library|License|Fits MIT
| zod|MIT|g yes
| sharp|Apache-2.0|g yes
| fancy-grid|GPL-3.0|b no
| tiny-dates|none|w ask
@ <path d="M24 6v32M14 41h20M9 13h30" stroke="#3B3F4A" stroke-width="3.500" stroke-linecap="round"/><path d="M3 28 10 13l7 15a7 7 0 0 1-14 0ZM31 28l7-15 7 15a7 7 0 0 1-14 0Z" fill="#FFB84D"/>

color-coat | Color coat | Gives each project a color of its own, by its language | appearance | Zoe Laurent | workspace |
+ command:Color them setting:Colors
# 4 projects
q shop | TypeScript, blue
q api | PHP, violet
q docs | Markdown, grey
q dotfiles | Shell, green
= Color them
@ <path d="M24 6C13 6 6 14 6 24s8 18 17 18c4 0 5-3 3.500-6s0-6 4.500-6h5c4 0 6-3 6-7C42 13 34 6 24 6Z" fill="#F3E3D3" stroke="#8A5A3C" stroke-width="3"/><circle cx="15" cy="21" r="3.500" fill="#E5484D"/><circle cx="23" cy="14" r="3.500" fill="#2F7DF6"/><circle cx="33" cy="18" r="3.500" fill="#1FA971"/><circle cx="16" cy="31" r="3.500" fill="#FFB84D"/>

quiet-nights | Quiet nights | Dims the window after sunset, and holds notices until the morning | appearance notifications | Ravi Menon | agents.read |
+ command:Quiet now setting:From setting:Until
# Tonight
q Quiet from | 20:30
q Until | 07:00
w Held back | 3 notices
= Quiet now
@ <rect x="6" y="9" width="36" height="25" rx="6" fill="#23264D"/><path d="M31 27a8 8 0 1 1-8-12 6.500 6.500 0 0 0 8 12Z" fill="#FFD98A"/><path d="M17 41h14" stroke="#23264D" stroke-width="4" stroke-linecap="round"/>
"""

FEATURED = ["pull-requests", "night-shift", "container-deck"]
NEW_YEAR = date(2026, 12, 26)

README = """# {name}

{description}.

## What it does

- **{first}** is where you find it{where}.
- It works in every project, and in each of your windows.
- What it shows is up to date whenever you look at it, and costs nothing while you do not.

## Set it up

{setup}

## Good to know

{name} asks for no more than it needs. It keeps its data in a folder of its own on your computer, and sends nothing to us.

| Key | Does |
|---|---|
| `Enter` | Opens what is selected |
| `r` | Loads it again |

Something wrong, or missing? [Open an issue]({repository}/issues).
"""

TONES = {"g": "#7FD49A", "b": "#F2777A", "w": "#F2A65A", "y": "#A9B1FF", "q": "#5F6570"}
STYLE = """
@font-face { font-family: M; font-weight: 100 800; src: url(FONT); }
* { box-sizing: border-box; margin: 0 }
body { width: 1120px; height: 640px; background: #17191F; color: #C9CDD6; font: 16px/27px M; display: grid; grid-template: 34px 1fr / 214px 1fr SIDE; overflow: hidden; font-variant-ligatures: none }
header { grid-column: 1 / -1; display: flex; gap: 46px; padding: 4px 24px 0 262px; color: #7C828D; background: #15181D }
header b { color: #F2A07A } header i { margin-left: auto; font-style: normal }
.box { margin: 12px 12px 14px; padding: 0 16px 12px; border: 1px solid #343944; border-radius: 6px; position: relative; min-width: 0 }
.box > h6 { position: absolute; top: -14px; left: 12px; padding: 0 8px; font: inherit; font-weight: 700; color: #A9B1FF; background: #17191F; white-space: pre } h6 span { color: #7C828D; font-weight: 400 }
.on { border-color: #F2A07A }
.p { padding-top: 14px } .p div { white-space: pre; overflow: hidden } .p .s { background: #2A2D35; margin: 0 -8px; padding: 0 8px } .p b i { font-style: normal; color: #17191F; border-radius: 3px; padding: 0 6px; margin-right: 10px; font-size: 13px }
.t { padding-top: 20px; color: #8B919D; opacity: .72 } .t b { color: #C9CDD6; font-weight: 400 } .t p { margin-bottom: 27px }
.v { padding-top: 20px } .v h2 { font: inherit; font-weight: 700; color: #E6E8ED; margin: 0 0 6px } .v h2:not(:first-child) { margin-top: 22px }
.r { display: grid; grid-template-columns: 24px 1fr; margin: 0 -8px; padding: 1px 8px; border-radius: 3px } .r.s { background: #2A2D35 }
.r small { font-size: 16px; color: #7C828D; grid-column: 2; white-space: nowrap; overflow: hidden; text-overflow: ellipsis } .r span { white-space: nowrap; overflow: hidden; text-overflow: ellipsis }
.dot { width: 10px; height: 10px; border-radius: 9px; align-self: center }
.a { display: flex; flex-wrap: wrap; gap: 12px; margin-top: 24px } .a span { padding: 2px 14px; background: #2A2D35; color: #E6E8ED; border-radius: 4px } .a span:first-child { background: #F2A07A; color: #17191F; font-weight: 700 }
.g { margin-top: 22px } .g u { display: block; height: 10px; margin-top: 8px; border-radius: 9px; background: #2A2D35; overflow: hidden } .g u i { display: block; height: 100%; background: #A9B1FF }
table { width: 100%; border-spacing: 0 } th { text-align: left; color: #7C828D; font-weight: 400; padding: 0 12px 8px 0; border-bottom: 1px solid #2A2D35 } td { padding: 6px 12px 6px 0 } tr:nth-child(2) td { padding-top: 14px } td .dot { display: inline-block; margin-right: 10px }
"""


def parse():
    for block in PLUGINS.strip().split("\n\n"):
        head, adds, *shown = block.split("\n")
        identity, name, description, categories, author, rights, more = (part.strip() for part in head.split("|"))
        yield {
            "id": identity, "name": name, "description": description, "categories": categories.split(), "author": author,
            "rights": rights.split(), "more": more.split(), "adds": [tuple(one.split(":", 1)) for one in split_adds(adds[2:])],
            "shown": shown[:-1], "icon": shown[-1][2:],
        }


def split_adds(text):
    kinds = ("panel:", "page:", "command:", "setting:")
    words, found = text.split(" "), []
    for word in words:
        if word.startswith(kinds):
            found.append(word)
        else:
            found[-1] += " " + word
    return found


def picture(plugin):
    """A page like floon's window, with what the plugin shows in it."""
    say = html.escape
    dot = lambda sign: f'<i class="dot" style="background:{TONES[sign]}"></i>'
    body, table = [], []
    first = True

    def close():
        if table:
            body.append("<table>" + "".join(table) + "</table>")
            table.clear()

    for line in plugin["shown"]:
        kind, text = line[0], line[1:].strip()
        if kind not in "!|":
            close()
        if kind == "#":
            body.append(f"<h2>{say(text)}</h2>")
        elif kind == "=":
            body.append('<div class="a">' + "".join(f"<span>{say(one)}</span>" for one in text.split(",")) + "</div>")
        elif kind == "%":
            title, done = text.split("|")
            body.append(f'<div class="g">{say(title)}<u><i style="width:{float(done) * 100}%"></i></u></div>')
        elif kind == "!":
            table.append("<tr>" + "".join(f"<th>{say(cell)}</th>" for cell in text.split("|")) + "</tr>")
        elif kind == "|":
            cells = [f"{dot(cell[0])}{say(cell[2:])}" if cell[1:2] == " " and cell[0] in TONES else say(cell) for cell in text.split("|")]
            table.append("<tr>" + "".join(f"<td>{cell}</td>" for cell in cells) + "</tr>")
        else:
            title, _, detail = text.partition(" | ")
            body.append(f'<div class="r{" s" if first else ""}">{dot(kind)}<span>{say(title)}</span><small>{say(detail)}</small></div>')
            first = False
    close()
    view = next(((kind, title) for kind, title in plugin["adds"] if kind in ("panel", "page")), ("panel", plugin["name"]))
    projects = "".join(
        f'<div{" class=s" if name == " 1 discount codes" else ""}>{mark}{say(name)}</div>'
        for mark, name in [
            ("<b><i style=background:#F2A07A>S</i>shop</b>", ""), (dot("y").replace("<i", '<i style="display:inline-block"', 0), " 1 discount codes"),
            ("", " 2 checkout"), ("", " 3 shell"), ("<b><i style=background:#62B6F7>A</i>api</b>", ""), ("", " 1 rate limit"),
            ("<b><i style=background:#6CCB8F>D</i>docs</b>", ""), ("", " 1 handbook"),
        ]
    )
    talk = (
        "<p><b>● The cart page already shows a discount line when the cart has a code, but it has no box for typing one in. I suggest this:</b></p>"
        "<p>- Add a small “Discount code” field with an Apply button under the totals.</p><p>- For a valid code, save it on the cart and show the new total.</p>"
        "<p>- For an unknown code, leave the cart unchanged and say so by the field.</p><p style=color:#F2A07A>✢ Harmonizing…</p>"
    )
    page = view[0] == "page"
    side = "0px" if page else "396px"
    main = f'<section class="box on v" style="padding:22px 28px">{"".join(body)}</section>' if page else f'<section class="box on t"><h6>discount code form</h6>{talk}</section>'
    panel = "" if page else f'<section class="box v"><h6>{say(view[1])} <span>─ Files ─ Git</span></h6>{"".join(body)}</section>'
    tab = say(view[1]) if page else "discount codes"
    return (
        f"<!doctype html><meta charset=utf-8><style>{STYLE.replace('FONT', (ROOT / 'fonts/jetbrains-mono.woff2').as_uri()).replace('SIDE', side)}</style>"
        f"<header><b>1 {tab}</b><span>2 checkout</span><span>3 shell</span><i>2 working · 1 needs you</i></header>"
        f'<section class="box p" style="margin-right:0"><h6>PROJECTS</h6>{projects}</section>{main}{panel}'
    )


def make():
    shutil.rmtree(DEMO, ignore_errors=True)
    (DEMO / "plugins").mkdir(parents=True)
    pictures = []
    for number, plugin in enumerate(parse()):
        identity = plugin["id"]
        code = DEMO / "code" / identity
        (code / "images").mkdir(parents=True)
        repository = f"https://github.com/floon-dev/{identity}" if plugin["author"] == "floon" else f"https://git.example.com/{plugin['author'].split()[0].lower()}/{identity}"
        (code / "icon.svg").write_text(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48">{plugin["icon"]}</svg>')
        manifest = "".join(
            f'[[views]]\ntitle = {json.dumps(title, ensure_ascii=False)}\nplace = "{"tab" if kind == "page" else "panel"}"\n' if kind in ("panel", "page")
            else f"[[{kind}s]]\ntitle = {json.dumps(title, ensure_ascii=False)}\n"
            for kind, title in plugin["adds"]
        )
        (code / "plugin.toml").write_text(manifest)
        first_kind, first = plugin["adds"][0]
        settings = [title for kind, title in plugin["adds"] if kind == "setting"]
        setup = "Nothing to set up: add it, and allow what it asks for."
        if settings:
            setup = "Add it, and set these under **Plugins** in floon:\n\n" + "\n".join(f"{at}. **{title}**" for at, title in enumerate(settings, 1)) + f"\n\nOr in a terminal:\n\n```sh\nfloon plugin set {identity}\n```"
        where = {"panel": ", beside Files and Git", "page": ", in a tab of its own", "command": " in a project's menu", "setting": " under Plugins"}[first_kind]
        (code / "README.md").write_text(README.format(**{**plugin, "first": first.rstrip("…"), "where": where, "setup": setup, "repository": repository}))
        pictures.append((picture(plugin), code / "images" / "1.png"))
        access = {
            "rights": plugin["rights"],
            "net": [one[4:] for one in plugin["more"] if one.startswith("net:")],
            "read": [], "write": [], "read_projects": "read:projects" in plugin["more"], "unlimited": "full" in plugin["more"],
        }
        seed = int(hashlib.sha256(identity.encode()).hexdigest(), 16)
        updated = NEW_YEAR - timedelta(days=number * 2 + seed % 3)
        (DEMO / "plugins" / f"{identity}.json").write_text(json.dumps({
            "id": identity, "repository": repository, "commit": hashlib.sha1(repr(plugin).encode()).hexdigest(),
            "about": {
                "name": plugin["name"], "description": plugin["description"], "version": f"{1 + seed % 3}.{seed % 7}.{seed % 4}",
                "author": plugin["author"], "license": "MIT" if seed % 4 else "Apache-2.0", "categories": plugin["categories"],
                "icon": "icon.svg", "images": ["images/1.png", "images/2.png"],
            },
            "access": access, "demo_dates": [updated.isoformat(), (updated - timedelta(days=seed % 40)).isoformat()],
        }, indent=2))
    (DEMO / "featured.json").write_text(json.dumps(FEATURED))
    # One sheet with all of them, cut apart: one start of the browser.
    from PIL import Image

    with tempfile.TemporaryDirectory() as work:
        frames = "".join(f'<iframe srcdoc="{html.escape(page)}"></iframe>' for page, _ in pictures)
        sheet = Path(work) / "sheet.html"
        sheet.write_text(f"<style>*{{margin:0}}iframe{{display:block;border:0;width:1120px;height:640px}}</style>{frames}")
        subprocess.run([
            "google-chrome", "--headless=new", "--disable-gpu", "--hide-scrollbars", "--allow-file-access-from-files", "--no-first-run",
            f"--user-data-dir={work}/profile", f"--window-size=1120,{640 * len(pictures)}", "--force-device-scale-factor=1.5", f"--screenshot={work}/sheet.png", sheet.as_uri(),
        ], check=True, capture_output=True, timeout=90)
        Image.MAX_IMAGE_PIXELS = None
        with Image.open(f"{work}/sheet.png") as whole:
            for at, (_, file) in enumerate(pictures):
                shown = whole.crop((0, at * 960, 1680, at * 960 + 960))
                shown.save(file)
                # What a panel shows, from close.
                if "Files ─ Git" in pictures[at][0]:
                    shown.crop((1090, 30, 1680, 960)).save(file.with_name("2.png"))
    print(f"made {len(pictures)} invented plugins in {DEMO}", file=sys.stderr)


if __name__ == "__main__":
    make()
