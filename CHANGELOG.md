# Changelog

## [0.99.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.98.2...firetower-v0.99.0) (2027-01-01)


### Features

* **desktop:** the Diff and Ship tabs go, and a changed file in the transcript opens the file ([#851](https://github.com/firetower-cloud/firetower/issues/851)) ([80bace9](https://github.com/firetower-cloud/firetower/commit/80bace9c55c87971dca24b5452e1943403ff159c))


### Bug Fixes

* **desktop:** an unpaid organisation resumes into the onboarding, and the app is not revealed before the gate ([#849](https://github.com/firetower-cloud/firetower/issues/849)) ([5f59d1b](https://github.com/firetower-cloud/firetower/commit/5f59d1be4ead6229e303d5fd550be3a45b20868d))

## [0.98.2](https://github.com/firetower-cloud/firetower/compare/firetower-v0.98.1...firetower-v0.98.2) (2026-12-31)


### Bug Fixes

* **desktop:** the cloud sign-in page's divider, field and line under the heading ([#846](https://github.com/firetower-cloud/firetower/issues/846)) ([052e343](https://github.com/firetower-cloud/firetower/commit/052e34359de1d821ce1de5cc26b529280d58023c))
* **server:** pin 0.98.1's migration to the release that carried it ([#844](https://github.com/firetower-cloud/firetower/issues/844)) ([53c1690](https://github.com/firetower-cloud/firetower/commit/53c1690ff787c93e1699afc7b6f92843732ecc1d))

## [0.98.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.98.0...firetower-v0.98.1) (2026-12-30)


### Bug Fixes

* **ci:** the phone's version is not pinned to a literal ([#842](https://github.com/firetower-cloud/firetower/issues/842)) ([07907b0](https://github.com/firetower-cloud/firetower/commit/07907b0a30e2aee4f770f4bc57742db3c6e897d5))

## [0.98.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.97.6...firetower-v0.98.0) (2026-12-29)


### Features

* **server:** an access record that says who reached what, at the level that ships ([#837](https://github.com/firetower-cloud/firetower/issues/837)) ([61a0a21](https://github.com/firetower-cloud/firetower/commit/61a0a213a4cf439421801689a13f07821628b1a1))

## [0.97.6](https://github.com/firetower-cloud/firetower/compare/firetower-v0.97.5...firetower-v0.97.6) (2026-12-29)


### Bug Fixes

* **server:** a schedule fires in its own organisation, and not while nobody is paying for it ([#836](https://github.com/firetower-cloud/firetower/issues/836)) ([1d05cb7](https://github.com/firetower-cloud/firetower/commit/1d05cb73c7b514f44a9309f47c1f5e4551de177a))
* **server:** an artifact is served to the organisation that owns it, not the installation's ([#834](https://github.com/firetower-cloud/firetower/issues/834)) ([48fc36e](https://github.com/firetower-cloud/firetower/commit/48fc36e8f0787f05addc6a74c330cc797eb0a55f))
* **server:** close two isolation gaps — a host delete with no organisation, and a connector tool cache with no check ([#835](https://github.com/firetower-cloud/firetower/issues/835)) ([c2a152e](https://github.com/firetower-cloud/firetower/commit/c2a152ea6de9c278617f50170eaaa3751a678ebb))

## [0.97.5](https://github.com/firetower-cloud/firetower/compare/firetower-v0.97.4...firetower-v0.97.5) (2026-12-29)


### Bug Fixes

* **server:** a session's tool call is refused when nobody is paying for its organisation ([#829](https://github.com/firetower-cloud/firetower/issues/829)) ([ab69f98](https://github.com/firetower-cloud/firetower/commit/ab69f98d52dcd0337970ef0753141b285843ced5))
* **server:** the event stream carries one organisation's events, not the fleet's ([#833](https://github.com/firetower-cloud/firetower/issues/833)) ([2dace56](https://github.com/firetower-cloud/firetower/commit/2dace56aac7673f659373401689385671e333f07))
* **server:** the rest of the connection path says so when a write lands nowhere ([#832](https://github.com/firetower-cloud/firetower/issues/832)) ([93a1f7c](https://github.com/firetower-cloud/firetower/commit/93a1f7ca6e27bd9d65595566ca3b20f841e47405))
* three unrelated defects — a readiness panel that guessed, a keyboard that threw, and a resume that landed wrong ([#830](https://github.com/firetower-cloud/firetower/issues/830)) ([13b166b](https://github.com/firetower-cloud/firetower/commit/13b166b765649763e941c1ded933ebafc5d524c8))

## [0.97.4](https://github.com/firetower-cloud/firetower/compare/firetower-v0.97.3...firetower-v0.97.4) (2026-12-29)


### Bug Fixes

* **server:** start-up reconnects to every organisation's machines, not only the installation's ([#827](https://github.com/firetower-cloud/firetower/issues/827)) ([8ce929c](https://github.com/firetower-cloud/firetower/commit/8ce929c75e70dac98fd82c725152118dc640b277))

## [0.97.3](https://github.com/firetower-cloud/firetower/compare/firetower-v0.97.2...firetower-v0.97.3) (2026-12-29)


### Bug Fixes

* **ci:** the macOS worker builds again, because its proc macros are no longer stripped ([#824](https://github.com/firetower-cloud/firetower/issues/824)) ([7cff16d](https://github.com/firetower-cloud/firetower/commit/7cff16df86dd7be6e4035ae6625d404e0df7afc5))

## [0.97.2](https://github.com/firetower-cloud/firetower/compare/firetower-v0.97.1...firetower-v0.97.2) (2026-12-29)


### Bug Fixes

* **server:** a session's tool call acts in the session's organisation, not the installation's ([#821](https://github.com/firetower-cloud/firetower/issues/821)) ([03773a0](https://github.com/firetower-cloud/firetower/commit/03773a048ccb15875575f1a739447751dcb958c8))

## [0.97.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.97.0...firetower-v0.97.1) (2026-12-28)


### Bug Fixes

* **desktop:** the conversation's composer wears the same edge as the home's ([#820](https://github.com/firetower-cloud/firetower/issues/820)) ([fa9a493](https://github.com/firetower-cloud/firetower/commit/fa9a4938492c2d1752a034e1c40cfa1247282867))

## [0.97.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.96.1...firetower-v0.97.0) (2026-12-28)


### Features

* **desktop:** the task tracker leaves the product, and nothing behind it moves ([#817](https://github.com/firetower-cloud/firetower/issues/817)) ([c578fb9](https://github.com/firetower-cloud/firetower/commit/c578fb9f32c0231798b1bbc1dee12c50b47425e3))


### Bug Fixes

* **desktop:** the radio wears no ember, and the machine step stops blocking ([#818](https://github.com/firetower-cloud/firetower/issues/818)) ([2d4d4fa](https://github.com/firetower-cloud/firetower/commit/2d4d4fa241fa13f0d78c010e42692dd00b38aba0))

## [0.96.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.96.0...firetower-v0.96.1) (2026-12-28)


### Bug Fixes

* **desktop:** a reload after checkout no longer strands the customer ([#815](https://github.com/firetower-cloud/firetower/issues/815)) ([6e2eb48](https://github.com/firetower-cloud/firetower/commit/6e2eb4852fe2dc02e634dec8404df2799f20ad23))

## [0.96.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.95.4...firetower-v0.96.0) (2026-12-28)


### Features

* **desktop:** the onboarding configures a Firetower rather than promising one ([#812](https://github.com/firetower-cloud/firetower/issues/812)) ([17c78a4](https://github.com/firetower-cloud/firetower/commit/17c78a45e458faf39d2185e568cdbad6b95597e4))

## [0.95.4](https://github.com/firetower-cloud/firetower/compare/firetower-v0.95.3...firetower-v0.95.4) (2026-12-28)


### Bug Fixes

* **desktop:** the agent step chose nothing, wore no marks, and the code step offered an empty box ([#809](https://github.com/firetower-cloud/firetower/issues/809)) ([33c4814](https://github.com/firetower-cloud/firetower/commit/33c481412e8e497a1d03aa0ae04aa1323c264650))

## [0.95.3](https://github.com/firetower-cloud/firetower/compare/firetower-v0.95.2...firetower-v0.95.3) (2026-12-27)


### Bug Fixes

* **desktop:** a worker install that fails in the onboarding now says so ([#808](https://github.com/firetower-cloud/firetower/issues/808)) ([f0bbdc7](https://github.com/firetower-cloud/firetower/commit/f0bbdc78e56347a96dfe00ca2e1ae0a620916bb4))

## [0.95.2](https://github.com/firetower-cloud/firetower/compare/firetower-v0.95.1...firetower-v0.95.2) (2026-12-27)


### Bug Fixes

* **desktop:** the agent step offered nothing, because the filter held the wrong strings ([#806](https://github.com/firetower-cloud/firetower/issues/806)) ([413779d](https://github.com/firetower-cloud/firetower/commit/413779d3537e03c369e40edc0b3deb4f28509ef8))

## [0.95.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.95.0...firetower-v0.95.1) (2026-12-27)


### Bug Fixes

* **desktop:** the onboarding had no width, so it drew 315px wide ([#804](https://github.com/firetower-cloud/firetower/issues/804)) ([227049a](https://github.com/firetower-cloud/firetower/commit/227049a84b27cd21ce9bf17f602225cc004adddd))

## [0.95.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.94.2...firetower-v0.95.0) (2026-12-27)


### Features

* **desktop:** the new cloud onboarding ([#802](https://github.com/firetower-cloud/firetower/issues/802)) ([af3cae0](https://github.com/firetower-cloud/firetower/commit/af3cae0762e1d14b9d472ecc7647dff25c5f7ce3))

## [0.94.2](https://github.com/firetower-cloud/firetower/compare/firetower-v0.94.1...firetower-v0.94.2) (2026-12-26)


### Bug Fixes

* **desktop:** the + belongs inside the Projects row, not beside it ([#799](https://github.com/firetower-cloud/firetower/issues/799)) ([c76efbf](https://github.com/firetower-cloud/firetower/commit/c76efbf581cd5253325426fc14711ed7a585225b))
* **release:** a web-app change must produce a version to deploy ([#801](https://github.com/firetower-cloud/firetower/issues/801)) ([863852e](https://github.com/firetower-cloud/firetower/commit/863852eae5321ebe83d6f7c5a247f983070bd63f))

## [0.94.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.94.0...firetower-v0.94.1) (2026-12-26)


### Bug Fixes

* **desktop:** one Schedules row, Projects as a destination, no chrome over nothing ([#797](https://github.com/firetower-cloud/firetower/issues/797)) ([6ca367d](https://github.com/firetower-cloud/firetower/commit/6ca367d17ddfc90c2d3fe4b6eb128fd567bf7c30))

## [0.94.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.93.0...firetower-v0.94.0) (2026-12-26)


### Features

* **desktop:** one always-open rail, and Settings as its own page ([#795](https://github.com/firetower-cloud/firetower/issues/795)) ([b7311f9](https://github.com/firetower-cloud/firetower/commit/b7311f98877496c653bb2561294ebeeb0348f24b))

## [0.93.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.92.1...firetower-v0.93.0) (2026-12-23)


### Features

* **auth:** a Google sign-in can come back to an installed app ([b052d49](https://github.com/firetower-cloud/firetower/commit/b052d49e8d7467e604eb39f64d1d12da9674a021))
* **mobile:** sign in to Firetower Cloud, with Google or an emailed code ([b20df9a](https://github.com/firetower-cloud/firetower/commit/b20df9a3a91c9f9bc6554e93b489546827f2dbae))


### Bug Fixes

* **access:** a grant is resolved in its directory's organisation, and provenance never refuses ([aaacce8](https://github.com/firetower-cloud/firetower/commit/aaacce8586a07c89bbb9d4884b06f269fce54b96))
* **access:** a grant or an exception names the principal of this organisation ([8bfd5fc](https://github.com/firetower-cloud/firetower/commit/8bfd5fc3640768db2c82fb268695ec8d8ced1da2))
* **server:** mend the rows that already name a principal next door ([17bf679](https://github.com/firetower-cloud/firetower/commit/17bf679d0da2061a99faf0b63310a59b6fc708df))

## [0.92.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.92.0...firetower-v0.92.1) (2026-12-22)


### Bug Fixes

* **auth:** an invitation asks whether the account it makes can get in ([f1784e7](https://github.com/firetower-cloud/firetower/commit/f1784e764a549e817fecb7d6246b4534a185e93c))
* **auth:** inviting somebody on a deployment with no password door ([6c7e0b3](https://github.com/firetower-cloud/firetower/commit/6c7e0b3d9e60c202ab93b470cb13136e03bd43d1))

## [0.92.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.91.1...firetower-v0.92.0) (2026-12-22)


### Features

* **auth:** a way in that is an emailed code and nothing else ([934f03d](https://github.com/firetower-cloud/firetower/commit/934f03d3a3ebaf5bda7e0cc5dfcc950cdb4a7108))
* **auth:** cloud sign-in is one page — Google or an emailed code ([b5a711c](https://github.com/firetower-cloud/firetower/commit/b5a711c338373e2f88e3b0ceed150895b65e8bd8))
* **auth:** POST /auth/code and /auth/code/answer ([3f6974e](https://github.com/firetower-cloud/firetower/commit/3f6974ec72a0a7bb50bf2043e261a0ec41832ff8))
* **auth:** sign in with Google, as a one-shot identity proof ([ff07c65](https://github.com/firetower-cloud/firetower/commit/ff07c65b73e2f695dde2e308c4866bdc29ce3fac))


### Bug Fixes

* **auth:** asking for a code costs the same whatever it finds ([ceabdaa](https://github.com/firetower-cloud/firetower/commit/ceabdaa21aaf959ca6845bdc71ddc0b463ec690b))
* **auth:** the email a sign-in code arrives in says what it is worth ([ec698c1](https://github.com/firetower-cloud/firetower/commit/ec698c1e6efbd8a5cb2fcef8ad9db4afb6f389fa))

## [0.91.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.91.0...firetower-v0.91.1) (2026-12-22)


### Bug Fixes

* **server:** strip the mark on the live tail, and name everybody ([79ff35e](https://github.com/firetower-cloud/firetower/commit/79ff35e5718abaa78da24ebb5f7bba0d5330d049))
* **server:** strip the mark on the live tail, and name everybody ([c88c99e](https://github.com/firetower-cloud/firetower/commit/c88c99eba790f8cd4add0cb9acbccb6a6bc17fe7))

## [0.91.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.90.1...firetower-v0.91.0) (2026-12-21)


### Features

* **desktop:** reveal an Environment variable's value, by asking ([9b0bd5d](https://github.com/firetower-cloud/firetower/commit/9b0bd5d8cf7460e84157fca3e53a8154279d9a5c))


### Bug Fixes

* **server:** a profile a team uses no longer blocks deleting the organisation ([1443a2e](https://github.com/firetower-cloud/firetower/commit/1443a2ec6678f473367cc12d991c5028e2d57f61))
* **server:** an organisation can be deleted after its subscription has been cancelled ([1233f35](https://github.com/firetower-cloud/firetower/commit/1233f35ff89c9b30373c9e093aefc5b91a62a39e))
* **server:** deleting an organisation keeps the accounts that were in it ([30ef713](https://github.com/firetower-cloud/firetower/commit/30ef713e55ef6fbe60eccb1b2ff03cc01c4c3d66))

## [0.90.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.90.0...firetower-v0.90.1) (2026-12-21)


### Bug Fixes

* **selling:** deleting an organisation ends its subscription ([f0709b8](https://github.com/firetower-cloud/firetower/commit/f0709b81ef9cd2af412833a860dca52a5e4b28a1))
* **selling:** deleting an organisation ends its subscription ([879722e](https://github.com/firetower-cloud/firetower/commit/879722e6f678931696fcfd0dbe9027fd0f15ce86))

## [0.90.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.89.0...firetower-v0.90.0) (2026-12-21)


### Features

* **server:** multiplayer sessions — two people, one conversation, every turn attributed ([228061c](https://github.com/firetower-cloud/firetower/commit/228061c9dff4f38ff3153c798434a25f3d560e81))

## [0.89.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.88.0...firetower-v0.89.0) (2026-12-21)


### Features

* **core:** refuse a variable name that makes something run code ([c7a5c7b](https://github.com/firetower-cloud/firetower/commit/c7a5c7b2363725df1b1d46907fdf46147235b3b6))
* **desktop:** Environments, the bundle every session in a project starts with ([02f55fb](https://github.com/firetower-cloud/firetower/commit/02f55fbf23aac18e3dd4db65825ee8a6928d3734))
* **server:** a session starts with its project's environment ([b35c8a5](https://github.com/firetower-cloud/firetower/commit/b35c8a563ba086d120f9e9cdb48217c0de5f1dc5))
* **server:** a session starts with its project's environment ([2d1cdd7](https://github.com/firetower-cloud/firetower/commit/2d1cdd761e00524164f069b300a7d0d1d9ba8893))
* **server:** an environment applies everywhere a session gets one ([b69d705](https://github.com/firetower-cloud/firetower/commit/b69d705fd022d73c17ffd4bca4143db39059e841))
* **server:** an environment applies everywhere a session gets one ([543d7e3](https://github.com/firetower-cloud/firetower/commit/543d7e3b34269bd766736ff3b401066bdf2b088d))
* **server:** an environment's variables take a pasted .env, in one write ([38040c2](https://github.com/firetower-cloud/firetower/commit/38040c2c0c8465d9de5ed3c2612abb042e5e78ca))
* **server:** environments, the shared answer to what a session starts with ([#753](https://github.com/firetower-cloud/firetower/issues/753)) ([68cff69](https://github.com/firetower-cloud/firetower/commit/68cff69d33bde008d98ca6dce1448367ed345fef))
* **server:** the HTTP surface for environments, and the contract for it ([6ec1832](https://github.com/firetower-cloud/firetower/commit/6ec1832fc97285b198b565be6b8b719398f083ed))
* **server:** the HTTP surface for environments, and the two prerequisites it makes live ([7c06e08](https://github.com/firetower-cloud/firetower/commit/7c06e08700c162dfe2fd78e5f19a4d999a607ae6))
* **worker:** an environment's setup script runs in the workspace ([3164a72](https://github.com/firetower-cloud/firetower/commit/3164a72f716a15d722f4c8917c7c0eda77207248))
* **worker:** an environment's setup script runs in the workspace ([f2a935e](https://github.com/firetower-cloud/firetower/commit/f2a935ef8fdc04ed168ddfb4089726afa934582e))


### Bug Fixes

* **billing:** a refusal that arrived is not a provider that was silent ([ef76d59](https://github.com/firetower-cloud/firetower/commit/ef76d59a9399c3d2c7402745e1a87106e4fd78aa))
* **billing:** a refusal that arrived is not a provider that was silent ([9872a78](https://github.com/firetower-cloud/firetower/commit/9872a781e958bd6d792c2876bc76323c24431249))
* **desktop:** name every agent in a sub-team, not its workspace ([f69dcdf](https://github.com/firetower-cloud/firetower/commit/f69dcdfb6911d5e8485f0cecd2452e9333511d22))
* **server:** an environment's variables move only if they are the environment's ([7510ff1](https://github.com/firetower-cloud/firetower/commit/7510ff1b350b48fd8009505f2ed8903028bd25f5))
* **server:** filing an environment requires admin on the destination ([7214c1b](https://github.com/firetower-cloud/firetower/commit/7214c1b6a1cb5c5afbce5a74ab409925db065c1a))
* **worker:** a blank workspace setup script forks no shell ([34c13d1](https://github.com/firetower-cloud/firetower/commit/34c13d13bb6cc00870f9b5515f6c53a0dfa82a24))
* **worker:** a failing setup script no longer stores the secrets it printed ([89cb637](https://github.com/firetower-cloud/firetower/commit/89cb63700fcd41594367a26910a4ac55c79ea3b4))
* **worker:** a failing setup script no longer stores the secrets it printed ([38662c8](https://github.com/firetower-cloud/firetower/commit/38662c8ea1ebd053818fc492e0c0e4926c4f765e))
* **worker:** a secret whose first character is a slash is redacted like any other ([09f2a49](https://github.com/firetower-cloud/firetower/commit/09f2a4963bde179cdfbdbd47def129c3aec85083))
* **worker:** a value written into a .env is in the secret set too ([abd358e](https://github.com/firetower-cloud/firetower/commit/abd358e81007f803be51069f698f07a0fadff3d8))
* **worker:** the setup script's own text is no longer kept in the event that says it ran ([573a2c4](https://github.com/firetower-cloud/firetower/commit/573a2c4f927f760cb1cb7f175e7831bb1c63750c))

## [0.88.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.87.0...firetower-v0.88.0) (2026-12-19)


### Features

* **paywall:** let Firetower Cloud say a subscription confirmation is stale ([7781f68](https://github.com/firetower-cloud/firetower/commit/7781f6855dc027b4463b1fc995b38480108e1f9f))
* **paywall:** let Firetower Cloud say a subscription confirmation is stale ([c98edf9](https://github.com/firetower-cloud/firetower/commit/c98edf9102c7220e8c4fcc084ebb29fe2cb89100))

## [0.87.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.86.0...firetower-v0.87.0) (2026-12-19)


### Features

* **delegate:** a session a person started with no profile can spawn one ([13018ca](https://github.com/firetower-cloud/firetower/commit/13018ca1406aeee0c2f4c77f124cabe5aa195f24))
* **delegate:** a session a person started with no profile can spawn one ([a38d4cf](https://github.com/firetower-cloud/firetower/commit/a38d4cf1c616c278ba65fda528ede1c02ed6c641))


### Bug Fixes

* **delegate:** the no-teams sentence states a fact one of its callers lacks ([58698f2](https://github.com/firetower-cloud/firetower/commit/58698f227e1e4049c14b5b7584a0d12ff10b8c45))
* **mail:** a Firetower whose organisation is called Firetower says it once ([420cdf7](https://github.com/firetower-cloud/firetower/commit/420cdf7b685489a41848434aec26e7add7fac2c3))
* **mail:** a Firetower whose organisation is called Firetower says it once ([f069601](https://github.com/firetower-cloud/firetower/commit/f069601cbcc575954dde0698d56252a4335a2c30))
* **sessions:** a plain agent keeps what it was told across a restart ([587ffe1](https://github.com/firetower-cloud/firetower/commit/587ffe1a06c51d59dad4890fbeb70003eb106c49))

## [0.86.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.85.1...firetower-v0.86.0) (2026-12-19)


### Features

* **selling:** deleting an organisation is refused while it still has things running ([f14d978](https://github.com/firetower-cloud/firetower/commit/f14d978df3a4ffc13d1ceec26412b02879a1e317))
* **selling:** deleting an organisation is refused while it still has things running ([6f741d2](https://github.com/firetower-cloud/firetower/commit/6f741d23414e9d830ba6511c07a2bf457fe0ccca))

## [0.85.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.85.0...firetower-v0.85.1) (2026-12-18)


### Bug Fixes

* **machines:** a POST with no body is refused 411 and never arrives ([c98583e](https://github.com/firetower-cloud/firetower/commit/c98583e33f3f087e20e616871b3f3819d64a93a2))
* **machines:** a POST with no body is refused 411 and never arrives ([d6a6abf](https://github.com/firetower-cloud/firetower/commit/d6a6abfa80fcec6ca3ce1e9d7cf8421e1aa80ef3))
* the header, not an empty body — `.body("")` sets no Content-Length ([ac7c2fd](https://github.com/firetower-cloud/firetower/commit/ac7c2fd6a2a3b587ba926bbaf309fde3c98b2896))

## [0.85.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.84.0...firetower-v0.85.0) (2026-12-18)


### Features

* **server:** rent over the credential this deployment already holds ([9c1715b](https://github.com/firetower-cloud/firetower/commit/9c1715b62693d76c13296ae3ddbd498b7625d4fa))
* **server:** rent over the credential this deployment already holds ([4567184](https://github.com/firetower-cloud/firetower/commit/4567184d00eb4748af9224e8b68867d58d62c0a3))

## [0.84.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.83.0...firetower-v0.84.0) (2026-12-17)


### Features

* **machines:** a shape publishes an hourly rate beside its monthly price ([54bfef2](https://github.com/firetower-cloud/firetower/commit/54bfef259986221cfebd58136f007a2526bf30ab))
* **machines:** the classes, with their architecture and region, on every screen that draws one ([629807f](https://github.com/firetower-cloud/firetower/commit/629807faf7469d3ba5d7c01a880bd7b572b4c2e0))
* **machines:** the classes, with their architecture and region, on every screen that draws one ([d3a564c](https://github.com/firetower-cloud/firetower/commit/d3a564cd9dca41d9a1b394e427510f3c3d75a2d4))
* the Billing pane, the seat gate, and seats that bill immediately ([dee8e27](https://github.com/firetower-cloud/firetower/commit/dee8e278e6585981fcf1e3f7a125ad4d3927d420))


### Bug Fixes

* **upgrade:** freeze the paywall migration, which 0.83.0 shipped ([583adcd](https://github.com/firetower-cloud/firetower/commit/583adcd5c08fa9bb346e2ea0ff1927c1774331e2))
* **upgrade:** freeze the paywall migration, which 0.83.0 shipped ([f6ebd02](https://github.com/firetower-cloud/firetower/commit/f6ebd02f15478ad9067c17acb1c007717150b193))

## [0.83.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.82.0...firetower-v0.83.0) (2026-12-16)


### Features

* **onboarding:** a pricing card, and a step count decided once ([de02495](https://github.com/firetower-cloud/firetower/commit/de02495fca3404bf7375df78ffca944b4f0c7b10))
* **onboarding:** a pricing card, and a step count decided once ([4bb4caa](https://github.com/firetower-cloud/firetower/commit/4bb4caa7efe51b417ef025be58a27dea920c2eff))
* **server:** an organisation that was never paid for cannot use Firetower ([d409ab4](https://github.com/firetower-cloud/firetower/commit/d409ab4305b7caae4f5adcef02d54ed4e5720bc2))
* **server:** Firetower Cloud cannot be used without paying ([dc92c3d](https://github.com/firetower-cloud/firetower/commit/dc92c3d5eb726472f426839bedf70785c7ad345d))


### Bug Fixes

* **onboarding:** the paywall's door onto step 2 is the resumed state ([08dd07d](https://github.com/firetower-cloud/firetower/commit/08dd07dd7f2fd7bc37f66ceb5aeadd8a2a8767e0))
* **server:** the paywall joins the audits that pin this boundary ([b1347c9](https://github.com/firetower-cloud/firetower/commit/b1347c9b37dfda8131971360f06600b867ae6e36))

## [0.82.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.81.0...firetower-v0.82.0) (2026-12-16)


### Features

* **accounts:** delete an organisation, and the two parts the schema cannot ([fd6cc88](https://github.com/firetower-cloud/firetower/commit/fd6cc88efd1dbcbc45c4711883b03aa92883f57c))
* an administrator can delete their organisation, and everything attached to it ([c2c6d44](https://github.com/firetower-cloud/firetower/commit/c2c6d440c08bf3b83db5e894eb8df1de34489f33))
* **api:** DELETE /api/v1/organizations/{orgId} ([22a9395](https://github.com/firetower-cloud/firetower/commit/22a9395bec523980889d9d89c16ee0e35bf5b4e7))
* **mobile:** the plan a conversation spends, and how full its context is ([a2a0593](https://github.com/firetower-cloud/firetower/commit/a2a05931bd6f55164595bd3c5588591cbee6a2ed))
* **server:** a deployment that sells organisations keeps telemetry on ([f2f10ba](https://github.com/firetower-cloud/firetower/commit/f2f10ba9664d0b43a1cd31b311dfd42a218eea4e))
* **server:** a deployment that sells organisations keeps telemetry on ([5f52088](https://github.com/firetower-cloud/firetower/commit/5f520888574e007a1a149c42068f9bc3785b34d4))


### Bug Fixes

* **api:** the one failure between cancelling and deleting says what happened ([f2ef8d0](https://github.com/firetower-cloud/firetower/commit/f2ef8d0182a1428ff41bbdc3dd467f1d6c10f9ff))
* **server:** name the plan a workspace may not spend ([9355a2e](https://github.com/firetower-cloud/firetower/commit/9355a2edf87a16f430da79166c732b11bede1c79))
* **server:** say the way out when a plan leaves the selection ([08e54b1](https://github.com/firetower-cloud/firetower/commit/08e54b1f09c88d6ac6915654e57e0470bceab597))
* **worker:** report the machine's memory when connecting ([1e9d713](https://github.com/firetower-cloud/firetower/commit/1e9d713e04fe4ad40599553137e2f3e4ff13ef34))
* **worker:** report the machine's memory when connecting ([b1c39ef](https://github.com/firetower-cloud/firetower/commit/b1c39ef66fc77102a0c128f2d883e2909f199a0c))

## [0.81.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.80.0...firetower-v0.81.0) (2026-12-13)


### Features

* **machines:** a rent request says which organisation is paying ([651a861](https://github.com/firetower-cloud/firetower/commit/651a861e4a0cf6253b7ed3e8efdb454391fabf50))

## [0.80.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.79.0...firetower-v0.80.0) (2026-12-12)


### Features

* **selling:** buy an organisation on this surface, and come back with one ([0a2a474](https://github.com/firetower-cloud/firetower/commit/0a2a474af2eb427af4b9df92b6ef6437bafd1e22))
* **selling:** buy an organisation on this surface, and come back with one ([5054d36](https://github.com/firetower-cloud/firetower/commit/5054d36c49d5f268c05456c8a565eae6f70a3f89))


### Bug Fixes

* **questions:** retire a question its own transcript shows as settled ([5d461ff](https://github.com/firetower-cloud/firetower/commit/5d461ff8d7f15da5bfec140657bf8dc1aba894cb))
* **questions:** retire a question its own transcript shows as settled ([4a48edf](https://github.com/firetower-cloud/firetower/commit/4a48edf28e3b1719bd40b1398dd8a6536ac19d0a))
* **server:** bound the mail a stock of accounts can buy, and count the caller not the balancer ([0cc25d3](https://github.com/firetower-cloud/firetower/commit/0cc25d3f64fcfd2dd329dc99dec115a8dc6cf7a6))
* **server:** bound the mail a stock of password-less accounts can buy ([63126b5](https://github.com/firetower-cloud/firetower/commit/63126b5e00d08680ef65deccaa1ab1f5362a64c6))
* **server:** count the caller behind a proxy, not the proxy ([3912b05](https://github.com/firetower-cloud/firetower/commit/3912b05ea1b1d08994d43cb4591748ddfe2694a5))
* **server:** place the session when an organisation is adopted ([eb7df5f](https://github.com/firetower-cloud/firetower/commit/eb7df5f30063dbf6118c433fe34ba47bc1e78541))
* **server:** place the session when an organisation is adopted ([8ad5ce7](https://github.com/firetower-cloud/firetower/commit/8ad5ce77fd22b46ec542739bb8cf30ce62a284c3))
* **upgrade:** freeze the migration that 0.79.0 shipped ([ec005f6](https://github.com/firetower-cloud/firetower/commit/ec005f648d1d25a6025be85bb33dd967044b48b7))

## [0.79.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.78.0...firetower-v0.79.0) (2026-12-12)


### Features

* **machines:** rent a machine, and name no provider in this repository ([08c48bd](https://github.com/firetower-cloud/firetower/commit/08c48bdfee4f086b2644382561b5b649dda4a272))
* **server:** sign up for Firetower Cloud ([e16c8e9](https://github.com/firetower-cloud/firetower/commit/e16c8e9993a92c336fe80809f503f8e2ef0d75f1))
* sign up for Firetower Cloud ([8a9d978](https://github.com/firetower-cloud/firetower/commit/8a9d978d7fd3406be9210d30da3f7a5cdc9802b1))


### Bug Fixes

* **server:** a first sign-in costs the same whatever the address is ([679b4c0](https://github.com/firetower-cloud/firetower/commit/679b4c0d2bbacde68fd95e32f6275361aea9e392))
* **server:** a first sign-in whose read fails answers like one that found nothing ([cd3c751](https://github.com/firetower-cloud/firetower/commit/cd3c7511eb945478dafa3f55a8573f02052e4799))
* **server:** a memberless account is not told the installation's organisation ([9800bf7](https://github.com/firetower-cloud/firetower/commit/9800bf782a37ece9a638227ea6ec34e227e4c71e))
* **server:** a rate limit on signing up, keyed on the address it comes from ([473f3db](https://github.com/firetower-cloud/firetower/commit/473f3db541e5fd740bde9824065a63e5682ed5d3))
* **server:** a signup can no longer be made to run out of names ([cb28543](https://github.com/firetower-cloud/firetower/commit/cb2854331f82233860f01652040c1e60193dcf68))
* **server:** a signup that made no account no longer answers 202 ([2c8d1f0](https://github.com/firetower-cloud/firetower/commit/2c8d1f02432ebef861ca473bf822e1c5fcafb31e))
* **server:** signing up is bounded by the address it comes from ([6dd4edf](https://github.com/firetower-cloud/firetower/commit/6dd4edf0c514ba63e392aec2c6b5fb48ef165b27))
* **terminal:** draw on the GPU, open a shell that completes, copy the selection ([58fa6ce](https://github.com/firetower-cloud/firetower/commit/58fa6cebfc3913b68801619aa56623c20c04dab9))
* **terminal:** draw on the GPU, open a shell that completes, copy the selection ([f8359e9](https://github.com/firetower-cloud/firetower/commit/f8359e95f27d0f9a9fb9458319a13ab9cbfdbb3a))
* **upgrade:** freeze the seven migrations that 0.78.0 shipped ([e784503](https://github.com/firetower-cloud/firetower/commit/e7845034830dc36c28fb05fc0486acd06279b7b8))

## [0.78.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.77.0...firetower-v0.78.0) (2026-12-07)


### Features

* **desktop:** invite somebody, and People picks its door from the deployment ([01e9c04](https://github.com/firetower-cloud/firetower/commit/01e9c04caecca4ac4b7efdf925439dbb3df33e7b))
* **desktop:** the invitation UI, and the organisation switcher redrawn ([bf81a97](https://github.com/firetower-cloud/firetower/commit/bf81a97b674ed444cd5275aaa4ad9167fcdcbe75))
* **server:** a principal can be a person in an organisation ([a546b4e](https://github.com/firetower-cloud/firetower/commit/a546b4e0943c769565df12e8fa10080a9fcc261d))
* **server:** a principal can be a person in an organisation ([44e7f72](https://github.com/firetower-cloud/firetower/commit/44e7f7264db6bb3a037e4556ee724bbc95f5a4d8))
* **server:** a read resolves a person in the organisation it is asked in ([77473a3](https://github.com/firetower-cloud/firetower/commit/77473a3957fd8548c84c63277b50d435734fcaec))
* **server:** a read resolves a person in the organisation it is asked in ([1ab586d](https://github.com/firetower-cloud/firetower/commit/1ab586d69e51f87fb8b4650173e433c354b6605a))
* **server:** a role is a membership, and users carries no organisation ([e892c24](https://github.com/firetower-cloud/firetower/commit/e892c24c0fcdfeb706f876f6748234d01c940832))
* **server:** a role is a membership, and users carries no organisation ([18c5f14](https://github.com/firetower-cloud/firetower/commit/18c5f1483537aab0ca3cf61692c2c3012748817e))
* **server:** an organisation for somebody who already has an account ([0129a8c](https://github.com/firetower-cloud/firetower/commit/0129a8c78d29b9b61ac537d874ff9323493d0bb5))
* **server:** an organisation for somebody who already has an account ([0508530](https://github.com/firetower-cloud/firetower/commit/05085300cc315d1785bf2fa3dd70dc5da92e92bd))
* **server:** create an organisation, with its first administrator ([24e27cd](https://github.com/firetower-cloud/firetower/commit/24e27cd21b6d0f0971b3194c589a1f82e3a2246f))
* **server:** create an organisation, with its first administrator ([7e4ac99](https://github.com/firetower-cloud/firetower/commit/7e4ac997b67d3fe86c4789b907c7f93ea410e205))
* **server:** invite somebody to an organisation by their email address ([3068b14](https://github.com/firetower-cloud/firetower/commit/3068b148ebc60b549822df99ae7334b69dea4c5e))
* **server:** invite somebody to an organisation by their email address ([e574f87](https://github.com/firetower-cloud/firetower/commit/e574f87ee8111c7b2aa634943ea75e43c28aef22))
* **server:** sign in for the first time with an emailed code ([4020989](https://github.com/firetower-cloud/firetower/commit/4020989f94c1dd50884866585bf692149e434de4))
* **server:** sign in for the first time with an emailed code ([4557396](https://github.com/firetower-cloud/firetower/commit/4557396ecccc4e144d6517187003df015c9b76e5))
* the sign-in code is eight boxes, and a pasted code is the code ([bb6a102](https://github.com/firetower-cloud/firetower/commit/bb6a102c2d3de9ec7ea3c5a3bbf23043dc824d89))


### Bug Fixes

* **server:** a second organisation can hold a credential ([a05b538](https://github.com/firetower-cloud/firetower/commit/a05b538f4bb945d670be02838e57fca84e9638ad))
* **server:** a second organisation can hold a credential ([ebe818e](https://github.com/firetower-cloud/firetower/commit/ebe818e12e5d704f8d8d1464bcafeb52f153b021))
* **server:** a second organisation is isolated but not usable, said out loud ([87c8c68](https://github.com/firetower-cloud/firetower/commit/87c8c68d11a787844ea69e2ee0e8539d68f995fe))
* **server:** a sign-in code is the string the message handed you ([811fb9c](https://github.com/firetower-cloud/firetower/commit/811fb9cacc960f4730ac31c9012f4f9d01817ccd))
* **server:** a sign-in policy may not leave only the first sign-in standing ([e33ffc1](https://github.com/firetower-cloud/firetower/commit/e33ffc11afc9460147c8aa371d246d5bfa07ecfa))
* **server:** a team's membership is only its own organisation's to change ([1d82694](https://github.com/firetower-cloud/firetower/commit/1d82694ab71c55377b0eab84bdac1a80770f01d3))
* **server:** a team's membership is only its own organisation's to change ([633d052](https://github.com/firetower-cloud/firetower/commit/633d052d616538fc92bb01a1020784fb1db7dd51))
* **server:** an invitation names the principal who wrote it ([424e631](https://github.com/firetower-cloud/firetower/commit/424e63141d03339146294f0e3f272857f3b0311d))
* **server:** an invitation names the principal who wrote it ([a251034](https://github.com/firetower-cloud/firetower/commit/a251034272c13a6bdda9984434e06cf16fbace4c))
* **server:** the unpublished markers move with the release that passed them ([5d1419f](https://github.com/firetower-cloud/firetower/commit/5d1419f7807526946bc1b59e5bbd56227d97bc24))
* **server:** what an independent security review found ([17cfd98](https://github.com/firetower-cloud/firetower/commit/17cfd98dac6929621324f98c3732e24e44debcf7))

## [0.77.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.76.0...firetower-v0.77.0) (2026-12-05)


### Features

* **clients:** the sign-in code step, in the browser and on the phone ([04adaca](https://github.com/firetower-cloud/firetower/commit/04adaca2bbfec671157b504378f9b1445a8a4262))
* **clients:** the sign-in code step, in the browser and on the phone ([d029069](https://github.com/firetower-cloud/firetower/commit/d0290692c258f2a63292bb675c2ee66d4f868a34)), closes [#640](https://github.com/firetower-cloud/firetower/issues/640)
* **server:** a way nothing in this build can finish is not a way in ([febc21b](https://github.com/firetower-cloud/firetower/commit/febc21bb61629036626ef7f10a7b2638df65e92a)), closes [#640](https://github.com/firetower-cloud/firetower/issues/640)

## [0.76.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.75.0...firetower-v0.76.0) (2026-12-05)


### Features

* a session can hand the whole task to a team it is not in ([d6e48cf](https://github.com/firetower-cloud/firetower/commit/d6e48cfaccdf4db77b13ca4d6d1f5d4ab60cf38e))


### Bug Fixes

* **server:** the "not in a team" spawn refusal names the teams you can see ([2bb17c2](https://github.com/firetower-cloud/firetower/commit/2bb17c2313a3465817c66b880a951abe6e98a184))

## [0.75.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.74.0...firetower-v0.75.0) (2026-12-04)


### Features

* **desktop:** switch organisation from the rail, and give the installation an identity of its own ([9357b92](https://github.com/firetower-cloud/firetower/commit/9357b92570353923119c0d64f1451396c131dfb0))
* **server:** /auth/me says what you are in each organisation ([fc5834d](https://github.com/firetower-cloud/firetower/commit/fc5834de2032a9955310b51d310b42c58ddce8a1))
* **server:** a deployment chooses its ways in, and a code proves an address ([66dc9b1](https://github.com/firetower-cloud/firetower/commit/66dc9b13cf8bda5d1498d044501d5d4dc8b57956))
* **server:** a deployment chooses its ways in, and a code proves an address ([7678598](https://github.com/firetower-cloud/firetower/commit/76785984ddccea9437fad67de27551b6e4668f52))
* **server:** a request acts in the organisation its session is looking at (M3a) ([#637](https://github.com/firetower-cloud/firetower/issues/637)) ([346d164](https://github.com/firetower-cloud/firetower/commit/346d1647d0f196bbde576c906a1668b4e62ad344))
* **server:** a state keyed to the organisation a request resolved ([29ca2dc](https://github.com/firetower-cloud/firetower/commit/29ca2dc163646609f9761c3be8bf773f8063a868))
* **server:** every handler acts in the organisation its request resolved ([e33fe7f](https://github.com/firetower-cloud/firetower/commit/e33fe7f340934f8c631d3feb63f50ea8bf330437))
* **server:** the installation has an identity of its own ([bc099c7](https://github.com/firetower-cloud/firetower/commit/bc099c7eb6fb7088d62a5c2a1879cc51de1cc552))


### Bug Fixes

* **server:** say what is measured, and what the exception actually does ([3a91339](https://github.com/firetower-cloud/firetower/commit/3a91339d16a4596c9e13cf937f3b8932206fcd59))
* **server:** switching an account off closes the trusted-proxy door too ([bfb5f39](https://github.com/firetower-cloud/firetower/commit/bfb5f394abfd4d87b2bd8ea05d2bb7857745a768))
* **server:** switching an account off closes the trusted-proxy door too ([5877399](https://github.com/firetower-cloud/firetower/commit/587739990e4b8dc642e1168d01fc007dd9330ef3))
* **tools:** a ninety-minute run has to show what it is doing ([db8300f](https://github.com/firetower-cloud/firetower/commit/db8300f48c99660a6b7e0cf317b6ee9e8423387f))
* **tools:** the mutation journal goes where --repair will look for it ([7e51451](https://github.com/firetower-cloud/firetower/commit/7e514514b7a1d5c8ff49d5fde6dbfd2e7390c02f))

## [0.74.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.73.0...firetower-v0.74.0) (2026-12-04)


### Features

* **server:** sign in as a person, and pick an organisation (M2) ([#631](https://github.com/firetower-cloud/firetower/issues/631)) ([565363e](https://github.com/firetower-cloud/firetower/commit/565363e2e7c6002b1b5f9c96ddfae92e4d757ea7))

## [0.73.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.72.0...firetower-v0.73.0) (2026-12-04)


### Features

* **server:** a mail layer, where no mail configured is a state ([#626](https://github.com/firetower-cloud/firetower/issues/626)) ([00c6395](https://github.com/firetower-cloud/firetower/commit/00c639569a5385af9c272e63e81fe441a58e1582))

## [0.72.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.71.0...firetower-v0.72.0) (2026-12-04)


### Features

* **limits:** one setting, and a boundary enforced on every path ([58013f2](https://github.com/firetower-cloud/firetower/commit/58013f2315d991fe0d10f0d05ca5413b6cd2b506))


### Bug Fixes

* **ci:** a squashed pull request must still say what it changes ([4fdd63e](https://github.com/firetower-cloud/firetower/commit/4fdd63e5a5006731426e96602548e7cad72d33e2))
* **ci:** a squashed pull request must still say what it changes ([ea6ce11](https://github.com/firetower-cloud/firetower/commit/ea6ce11270ec1eef6f00274b566a39f2bb555b6b))

## [0.71.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.70.0...firetower-v0.71.0) (2026-12-03)


### Features

* **server:** a person can belong to several organisations (M1, expand) ([#623](https://github.com/firetower-cloud/firetower/issues/623)) ([acc305d](https://github.com/firetower-cloud/firetower/commit/acc305d6a83154eb7e7035df8fb2c82bdd68feb7))


### Bug Fixes

* **server:** a connector's credential key was the deployment's, not a tenant's ([#620](https://github.com/firetower-cloud/firetower/issues/620)) ([2f6aa93](https://github.com/firetower-cloud/firetower/commit/2f6aa93c3b0e1858816635427eeb21b564df68b3))

## [0.70.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.69.0...firetower-v0.70.0) (2026-12-03)


### Features

* **server:** row-level security underneath the typed org-scoping (slice D) ([#617](https://github.com/firetower-cloud/firetower/issues/617)) ([6db67b7](https://github.com/firetower-cloud/firetower/commit/6db67b7c216dfcebe09bc3e2bd28e423093aff5d))

## [0.69.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.68.0...firetower-v0.69.0) (2026-12-03)


### ⚠ BREAKING CHANGES

* **server:** Preview and artifact links from before this upgrade stop working. Open the preview or artifact again for a new link. Sessions, workspaces and artifacts are unaffected.

### Features

* **server:** a machine belongs to exactly one organisation ([0e8b172](https://github.com/firetower-cloud/firetower/commit/0e8b1724f9ea001b4b6da6d0b094142eff64f78b))
* **server:** C2 release 2 — events and agent_lines require an organisation ([93e5656](https://github.com/firetower-cloud/firetower/commit/93e565665e2b301a5a2686df11ff7669ed0381c9))
* **server:** carry the organisation on a pending connector authorization ([ff63522](https://github.com/firetower-cloud/firetower/commit/ff635228771e2065b01f3f8a7972bb6990c6cb90))
* **server:** each organisation signs its own preview and artifact addresses ([5b0d0df](https://github.com/firetower-cloud/firetower/commit/5b0d0df5f373934700adc3d30269305bec9329e0))
* **server:** route session reads through the scoped handle (wip) ([4ba5864](https://github.com/firetower-cloud/firetower/commit/4ba58640224839e9d479853c5a6f1bd48cb1b263))
* **server:** scope the session satellites and host_by_name (wip) ([136fe59](https://github.com/firetower-cloud/firetower/commit/136fe5931724313d769574af3b1fe42edcbc8a38))
* **server:** sessions carry an organisation, and number per one ([25e7dea](https://github.com/firetower-cloud/firetower/commit/25e7deaf4de73fda8f897001c9d5f9c68ce35132))
* **server:** sessions carry an organisation, and number per one ([05abdd5](https://github.com/firetower-cloud/firetower/commit/05abdd5c9197f50ac96dafbab8c72ba26769bb32))
* **server:** workspaces, agents and agent accounts learn their organisation ([0448948](https://github.com/firetower-cloud/firetower/commit/04489485b59f15d2c324f67b8d36f0dadbc39942))
* **server:** workspaces, agents and agent accounts learn their organisation ([d8dc364](https://github.com/firetower-cloud/firetower/commit/d8dc364913cfee323b244e297f3c7fee590e26e3))
* **sshkey:** each organisation dials out as itself, including on disk ([a73195c](https://github.com/firetower-cloud/firetower/commit/a73195c2a62134679ff495071b741c63ba61c43f))
* **sshkey:** each organisation dials out as itself, including on disk ([a0ee9b2](https://github.com/firetower-cloud/firetower/commit/a0ee9b2cf1d471ac9d96807ceeee91fd651600f5))
* **vault:** every call site reaches a secret as an organisation ([de42069](https://github.com/firetower-cloud/firetower/commit/de42069ce7d52350faf8c66ef45d6bfdd3574311))
* **vault:** every call site reaches a secret as an organisation ([d32467e](https://github.com/firetower-cloud/firetower/commit/d32467ed6ff42bfb9070a36730a984856d6307f6))
* **vault:** every call site reaches a secret as an organisation ([fe451d1](https://github.com/firetower-cloud/firetower/commit/fe451d1f5fe564dbc22e90ae5a3e5130aff37845))
* **vault:** every call site reaches a secret as an organisation ([fbbc5c8](https://github.com/firetower-cloud/firetower/commit/fbbc5c8cd7ce2db6a1ea3a620ebac39a01da8450))
* **vault:** the identity can carry an organisation, and says which sealed it ([ee82390](https://github.com/firetower-cloud/firetower/commit/ee8239099f51e64f384ae3398c6ae57aef9e0c3a))
* **vault:** the identity can carry an organisation, and says which sealed it ([6fe0972](https://github.com/firetower-cloud/firetower/commit/6fe0972473c29dfd8cacbb5b76207686f879798a))


### Bug Fixes

* **server:** a leaked user id is not a way into another organisation ([45688af](https://github.com/firetower-cloud/firetower/commit/45688afeeae4d69ad9a7c3454242c9cd068da32b))
* **server:** a leaked user id is not a way into another organisation ([843a1ce](https://github.com/firetower-cloud/firetower/commit/843a1cea1a40eee1655c2ab3ef6e860ed7953aa0))
* **server:** authentication off is no longer a way past a trusted proxy header ([da106cb](https://github.com/firetower-cloud/firetower/commit/da106cbf84db92072ac864ef4e4d6b10f296a0dc))
* **server:** authentication off is no longer a way past a trusted proxy header ([6f51614](https://github.com/firetower-cloud/firetower/commit/6f51614c4896401166de0f6b5c444f9ba5255cd8))
* **server:** correct a written reason that was wrong about schedules ([000cc5f](https://github.com/firetower-cloud/firetower/commit/000cc5f5b359a7aab5d0341e8f109315a1113c04))
* **server:** migrations apply unattended on an installation with history ([#615](https://github.com/firetower-cloud/firetower/issues/615)) ([9a8f07f](https://github.com/firetower-cloud/firetower/commit/9a8f07f6cd48f23ee62a88bda9636346f190ab7c))
* **server:** offboarding deleted another organisation's machines ([fb21c5d](https://github.com/firetower-cloud/firetower/commit/fb21c5dab875816b099f7dd44358e30a41191d0f))
* **server:** offboarding deleted another organisation's machines ([1416d5c](https://github.com/firetower-cloud/firetower/commit/1416d5c576ce1f982c842d5b46d474872bf88bc5))
* **server:** put the organisation in front of filed_where ([791f2d1](https://github.com/firetower-cloud/firetower/commit/791f2d1dbf49b17385b285b2b63c20c014bf9fe9))
* **server:** put the organisation in front of filed_where ([b90f3a1](https://github.com/firetower-cloud/firetower/commit/b90f3a149525142a3df6659672b1e3114caa8b5e))
* **server:** repos was a whole table no query filtered ([29e8c5d](https://github.com/firetower-cloud/firetower/commit/29e8c5d00045d79a461093b63563e6acff261c5b))
* **server:** repos was a whole table no query filtered by organisation ([29f21b8](https://github.com/firetower-cloud/firetower/commit/29f21b8a7d55d0ea2dda083ec17a038d58bcf7cb))
* **server:** require org_id on events and agent_lines without a long lock ([#616](https://github.com/firetower-cloud/firetower/issues/616)) ([be4229b](https://github.com/firetower-cloud/firetower/commit/be4229ba411d596db25995c8fdca154b78cab88f))
* **server:** the refusal to start a run matches the refusal beside it ([f357963](https://github.com/firetower-cloud/firetower/commit/f357963dccf7f2708076097e2335c8a66451c37f))
* **sshkey:** the refusal says what Firetower could not do ([f74a5b5](https://github.com/firetower-cloud/firetower/commit/f74a5b5a433b4fabc08810e7526cff95be127132))


### Reverts

* "feat(vault): every call site reaches a secret as an organisation" ([afed83a](https://github.com/firetower-cloud/firetower/commit/afed83a6a1a8a204c3c5eccba59b35b671854e1a))
* restore ticket C3, which the [#599](https://github.com/firetower-cloud/firetower/issues/599) merge removed from main ([91c63f1](https://github.com/firetower-cloud/firetower/commit/91c63f1812e246b98898f53c9a84da2529ca09dd))

## [0.68.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.67.0...firetower-v0.68.0) (2026-12-02)


### Features

* multi-tenancy slices A, B and C — one branch, in dependency order ([f44797c](https://github.com/firetower-cloud/firetower/commit/f44797c7df3304ab956ff9f918141a62b0f2185c))


### Bug Fixes

* **db:** move A4's migration past a version that main now uses ([884b01b](https://github.com/firetower-cloud/firetower/commit/884b01b53fd043d55e773e402826ff4b6e64bede))

## [0.67.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.66.0...firetower-v0.67.0) (2026-12-01)


### Features

* a project can be filed in a directory, and its workspaces go with it ([f081c27](https://github.com/firetower-cloud/firetower/commit/f081c2732d8ff4dbdf6ce663c275d8637e2c9f7a))
* a project shows the artifacts its workspaces made ([7361e35](https://github.com/firetower-cloud/firetower/commit/7361e35bd998c44e6072836a6c8c9a1df63eb365))
* a project's artifacts, where they are useful ([be39436](https://github.com/firetower-cloud/firetower/commit/be39436c169ef66e2a491a1ad08148e39ad29aa5))
* **desktop:** the project's location chip opens the sharing sheet ([8710c0b](https://github.com/firetower-cloud/firetower/commit/8710c0b87c9cfb751458153da5cad6d4b15aef32))
* **projects:** a project shows the artifacts its workspaces made ([4c0987b](https://github.com/firetower-cloud/firetower/commit/4c0987b78f8fb4a6dfd1a31bafe63cecbd68d9c5))
* **projects:** a project's artifacts, where they are useful ([ce83b42](https://github.com/firetower-cloud/firetower/commit/ce83b42378db3913f3afa38e97082fd890fd6273))
* **server:** a project can be filed in a directory, and its workspaces go too ([6bc7f26](https://github.com/firetower-cloud/firetower/commit/6bc7f26482fea40487dc47dc86fe4aaa3c2d64e4))
* **server:** a project can be made in a directory ([30c4638](https://github.com/firetower-cloud/firetower/commit/30c4638b202870438b5d1f05c9d622916fe79f37))
* **server:** a project in a directory says where a new workspace is born ([ab17b58](https://github.com/firetower-cloud/firetower/commit/ab17b58cd4ee7101160b2692850aec8f80ba7499))


### Bug Fixes

* **desktop:** a directory holding a project does not read as empty ([e366c70](https://github.com/firetower-cloud/firetower/commit/e366c702189402c580e83f8f00a11b74eee60d59))
* **desktop:** the picker says the rule it now enforces ([056f2c1](https://github.com/firetower-cloud/firetower/commit/056f2c1ed8a2a8f715457d40a678a4792825a8e0))
* **server:** count only the workspaces in a project the asker can open ([8f32953](https://github.com/firetower-cloud/firetower/commit/8f329534bbc0e63ea0f049f6a2769f221b39cc84))
* **server:** hold the project still while a workspace joins it ([2908f12](https://github.com/firetower-cloud/firetower/commit/2908f12649d4429eac7725dc3c9c6818ea32770c))

## [0.66.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.65.0...firetower-v0.66.0) (2026-12-01)


### Features

* **desktop:** a project page is Home's column, with Home's chips ([8e18f4e](https://github.com/firetower-cloud/firetower/commit/8e18f4e016a3fcf35b078574852d57efad201bb5))
* projects — group workspaces without touching who can reach them ([30ae282](https://github.com/firetower-cloud/firetower/commit/30ae2828b54ec46b5d1916d29a5c618c6ab94abe))
* projects, and the list page that makes one ([2cf5a75](https://github.com/firetower-cloud/firetower/commit/2cf5a75675998e1db2b54dc1061dcf121b04238e))
* put workspaces in projects ([995cc1d](https://github.com/firetower-cloud/firetower/commit/995cc1da70dd750c8157ca710b18f6f65b7f636c))
* the screens that put workspaces in projects ([6e9ffe4](https://github.com/firetower-cloud/firetower/commit/6e9ffe45d879b279f3f6a0c31662d57f67e86c91))


### Bug Fixes

* **desktop:** a project's workspaces open, and nothing asks you to add one ([d43c7b9](https://github.com/firetower-cloud/firetower/commit/d43c7b9900ea4919b662fd79990cacfc8a94f76b))
* **desktop:** ending a workspace from a project goes through the teardown ([f82115c](https://github.com/firetower-cloud/firetower/commit/f82115c5ee9149df2bc1a5362865f753641f7d86))
* **desktop:** Start something here retires with the row that said it ([e3e168f](https://github.com/firetower-cloud/firetower/commit/e3e168f09e057061a284d8b472781457bd5785aa))
* **desktop:** the composer's project chip names itself when empty ([76a6071](https://github.com/firetower-cloud/firetower/commit/76a60714f852bb155af7b58761c395f66f861862))
* **desktop:** the picker says the rule scoped the list, not that you have none ([a64b44e](https://github.com/firetower-cloud/firetower/commit/a64b44e0d58729657a487b0f83dd645b383a08f4))
* **desktop:** the rail's project head is two targets, not one ([f688d7d](https://github.com/firetower-cloud/firetower/commit/f688d7dea1fd875b459d9e663b1b4a028c40127e))
* **desktop:** the row's menu is two items and looks like the others ([53a7bf4](https://github.com/firetower-cloud/firetower/commit/53a7bf48fa6437af23a7f63e743418746468b7ba))
* **desktop:** the scoped-empty line states the rule, not one route to it ([c9f052a](https://github.com/firetower-cloud/firetower/commit/c9f052aff5096e429ffbad882c2733fc8ed137c9))
* **server:** a project id goes only to somebody who can see the project ([a893605](https://github.com/firetower-cloud/firetower/commit/a89360574387386687b827560e58ca8ddcb30a9f))

## [0.65.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.64.1...firetower-v0.65.0) (2026-11-30)


### Features

* **server:** the agent names the branch on the turn it names the workspace ([5c9e84b](https://github.com/firetower-cloud/firetower/commit/5c9e84b02bf047aff742ab8af92b002862012b9e))


### Bug Fixes

* **desktop:** the branch a composer previews is a name, not the sentence somebody typed ([d7d6ee9](https://github.com/firetower-cloud/firetower/commit/d7d6ee93276c8c2528bd3ff1ea22f8702cc77468))
* **server:** ending a place ends what its already-ended agents started ([f1252d4](https://github.com/firetower-cloud/firetower/commit/f1252d44728c711a24eb8ddf2e469a96e86a4e7d))
* **server:** the branch move is taken off the agent's turn ([53e37d7](https://github.com/firetower-cloud/firetower/commit/53e37d722ce1f8d812297df42abec7ba49b889a9))
* **server:** the branch-move contract says what the code does, and a title stops wearing the branch's cap ([966216c](https://github.com/firetower-cloud/firetower/commit/966216c91e893470630ae0546ca085445830e439))

## [0.64.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.64.0...firetower-v0.64.1) (2026-11-30)


### Bug Fixes

* **server:** removing a session ends everything below it, at any depth ([fbcf746](https://github.com/firetower-cloud/firetower/commit/fbcf746a6c20e976867bbd01e1d450f77c7ab4e3))
* **server:** removing a session ends everything below it, at any depth ([3ceb82d](https://github.com/firetower-cloud/firetower/commit/3ceb82d0a3a7c041387dac20812a24ea20084977))

## [0.64.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.63.0...firetower-v0.64.0) (2026-11-30)


### Features

* **server:** a lead can remove its own children with `children` `remove` ([0efc2c2](https://github.com/firetower-cloud/firetower/commit/0efc2c27e3b8cb42b911336bee94d941f439691b))
* **server:** a lead can remove its own children with `children` `remove` ([d28996d](https://github.com/firetower-cloud/firetower/commit/d28996d79d037e805160c89ecb6374791e16f521))

## [0.63.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.62.0...firetower-v0.63.0) (2026-11-28)


### Features

* **server:** serve only the application; the old admin addresses redirect into it ([6af6c1a](https://github.com/firetower-cloud/firetower/commit/6af6c1a471ab97c7be24256781f442b3bef1f069))

## [0.62.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.61.0...firetower-v0.62.0) (2026-11-28)


### Features

* **desktop:** change your own email on the Account page in a browser ([0d785e2](https://github.com/firetower-cloud/firetower/commit/0d785e23e27f794bdfb5a49c4721f60156fa86ac))

## [0.61.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.60.0...firetower-v0.61.0) (2026-11-28)


### Features

* **web:** the control plane's tabs carry the mark ([e8c49e5](https://github.com/firetower-cloud/firetower/commit/e8c49e50e73b1fd546ee76ddba7d4d8044700e04))


### Bug Fixes

* the renderer stops being a desktop app in a browser tab ([f860ec5](https://github.com/firetower-cloud/firetower/commit/f860ec533f50c4e0ee556b45481b9328e01206d4))
* **web:** the fallback icon decodes, so the site still builds ([c8a26e5](https://github.com/firetower-cloud/firetower/commit/c8a26e53397b79d6605167d80f5a93f44dc73def))

## [0.60.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.59.1...firetower-v0.60.0) (2026-11-27)


### Features

* **server:** the deployment screen can tell two builds apart ([bbcdb0d](https://github.com/firetower-cloud/firetower/commit/bbcdb0d2cb1d228723272e62ade2740863168b76))
* **server:** the deployment screen can tell two builds apart ([d7a48ba](https://github.com/firetower-cloud/firetower/commit/d7a48ba60ed56e5a2fb02855d0cefd52b8e9ceae))

## [0.59.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.59.0...firetower-v0.59.1) (2026-11-27)


### Bug Fixes

* **worker:** a macOS worker kills what its workspaces left running too ([d6c6c66](https://github.com/firetower-cloud/firetower/commit/d6c6c66479b6d97cf3d4b0b76b201a46e9d82033))
* **worker:** a macOS worker kills what its workspaces left running too ([ebf3de5](https://github.com/firetower-cloud/firetower/commit/ebf3de523f43f160b227564026f65f9e66676398))
* **worker:** destroying a workspace kills the processes it left running ([83a25e0](https://github.com/firetower-cloud/firetower/commit/83a25e0e7df546c0aedb26f4aed97e9c24886f35))
* **worker:** destroying a workspace kills the processes it left running ([8e67f38](https://github.com/firetower-cloud/firetower/commit/8e67f3830c6f899fa7a3ab2ab1dd67cceac715c6))
* **worker:** one workspace's probe must not answer for another's ([af20361](https://github.com/firetower-cloud/firetower/commit/af2036170b39473b5bd6f2738a1b9a038e7430af))

## [0.59.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.58.0...firetower-v0.59.0) (2026-11-27)


### Features

* **connectors:** Google Workspace, end to end ([5c39e4e](https://github.com/firetower-cloud/firetower/commit/5c39e4eb6600325bcd0e59cd3a8cf88d0019949e))
* **connectors:** supply an OAuth application for a server that registers none ([4b55238](https://github.com/firetower-cloud/firetower/commit/4b552389f1a6f62ac958e71570ea6404e3083052))
* **connectors:** the eleven servers that need an application now say where ([d8ea885](https://github.com/firetower-cloud/firetower/commit/d8ea88573a6c6c9219362d52d194771bd849b4d1))
* **library:** a connected server says so and can be acted on, and the composer list is capped ([b42ce17](https://github.com/firetower-cloud/firetower/commit/b42ce17f02dd898f3cd4e31559984e3a01859f27))
* **library:** a name for people, a page for browsing, and one button everywhere ([2bbb145](https://github.com/firetower-cloud/firetower/commit/2bbb14511d2268ef377c31e030d444adf8cea5fe))
* **library:** list the things, not the folders they arrived in ([b11c2ab](https://github.com/firetower-cloud/firetower/commit/b11c2ab42c69b6ff874832c50cea4f3f830eb3fc))
* **library:** the form opens where Connect was pressed ([889e659](https://github.com/firetower-cloud/firetower/commit/889e659a69f6bf8380ad0b4877bcc532c64d704e))
* **marketplace:** read a repository of plugins, and take a pinned copy ([67dc4ba](https://github.com/firetower-cloud/firetower/commit/67dc4baaa804816a5dbaabb2f5926638bc8ca405))
* **marketplace:** the renamed repository, and a token to read it with ([b98655b](https://github.com/firetower-cloud/firetower/commit/b98655bcbc73493b63655a365310b8c382d35bd3))
* **plugins:** a row can be taken back, and adding one asks to connect it ([83e0930](https://github.com/firetower-cloud/firetower/commit/83e0930f37b854eb3d9c0b45af778c0cfa79833a))
* **plugins:** open one and read what is in it, and quieten the row ([d0f562b](https://github.com/firetower-cloud/firetower/commit/d0f562b7070bf3b338e1458085ea4e5d995d00d8))
* Skills & MCP — a marketplace of 79 servers, and the three levels that scope them ([ce20123](https://github.com/firetower-cloud/firetower/commit/ce20123a0322b694474d4c6bd941e617c7eba459))
* **skills:** a contract is not a capability, and has no switch ([eb353b2](https://github.com/firetower-cloud/firetower/commit/eb353b26f56813259ad5b9e66e394b69e2d5dec1))
* **skills:** skill-creator is a contract too, and each one says why ([a1eae76](https://github.com/firetower-cloud/firetower/commit/a1eae76b8975db7999fc45af2daee5ee9b8c7319))
* **teams:** a position adds skills and servers, for one team only ([7400773](https://github.com/firetower-cloud/firetower/commit/7400773743a708411ca9b900db3b17dc6074dff2))
* the switch moves to the composer, and a server that cannot connect says so ([1bc7a8e](https://github.com/firetower-cloud/firetower/commit/1bc7a8e114a2caf15cf2a6079fd336a933a0d76e))


### Bug Fixes

* a dotted server name took Codex's whole config down, and Stripe read as dead ([1afe186](https://github.com/firetower-cloud/firetower/commit/1afe18606b7132b8ae8fe5e03605d7f860f89433))
* **composer:** the one list people open every time was still showing slugs ([026766f](https://github.com/firetower-cloud/firetower/commit/026766f5c2c1b9f9d4828eeed29f0ab801744422))
* **connectors:** a refused registration is not a dead end, and Google needs asking ([b55b653](https://github.com/firetower-cloud/firetower/commit/b55b6531950014fddd4223e055828b8393183b1b))
* **connectors:** read the metadata pointer when the scheme is glued to it ([e2eebe4](https://github.com/firetower-cloud/firetower/commit/e2eebe4d3017311d51b0ea38c0f7d5339ee1a9c3))
* **connectors:** the narrowing applied on the first press and no press after ([5f0d9c1](https://github.com/firetower-cloud/firetower/commit/5f0d9c1a2be239abaf6cdc28ed84a7eefcd43032))
* **connectors:** the refusal said the product could not help, and it can ([81607a3](https://github.com/firetower-cloud/firetower/commit/81607a35bb65da5d474c7ca31487ef4e22a1602f))
* **library:** one press, named for the point of it, reporting in place ([3cce66b](https://github.com/firetower-cloud/firetower/commit/3cce66b90664e805c14e92b346aa71707f28c0ac))
* **library:** the dead click, the silent overwrite, and one credential per server ([1f45ace](https://github.com/firetower-cloud/firetower/commit/1f45ace4ee21e2ddc511e7ecd5354290ce6d8e4e))
* **marketplace:** a source nobody has read is read when somebody looks ([5d4a18d](https://github.com/firetower-cloud/firetower/commit/5d4a18d43fc5bbb4ba9ec77b7f4c7b30b7334ddd))
* **marketplace:** the comma that shipped, and the test that lets one ([da3bb19](https://github.com/firetower-cloud/firetower/commit/da3bb190b5121a1198e257e1f5dec4ef5cde7c32))
* **migrations:** two migrations claimed the same version ([28a2b9e](https://github.com/firetower-cloud/firetower/commit/28a2b9ebd72005a5b84784e7399ce0979d5ed443))
* **server:** a version kept through a stopped check is shown, not offered ([81fb08a](https://github.com/firetower-cloud/firetower/commit/81fb08a43e5159877f673c4b25d7515c37ba19e5))


### Performance Improvements

* **library:** the form goes up first, and the zipball is not fetched twice ([cf20976](https://github.com/firetower-cloud/firetower/commit/cf20976435eabe7ef3dada68fe4f8b651fd5a18e))

## [0.58.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.57.0...firetower-v0.58.0) (2026-11-24)


### Features

* **server:** an agent can read a whole skill, and one file of its bundle ([dd6a89d](https://github.com/firetower-cloud/firetower/commit/dd6a89dedf4113c077e6a87bb678da1dae44029b))
* workspaces that name themselves ([1b2f7f2](https://github.com/firetower-cloud/firetower/commit/1b2f7f28f392acb7761b2e9b314451f8977299ab))
* workspaces that name themselves ([960480f](https://github.com/firetower-cloud/firetower/commit/960480f2b0cc77e1847fbcf31bd20a2e9a5c7c37))


### Bug Fixes

* **server:** the skill listing's worked example comes back as text, and a size reaches megabytes ([41185e7](https://github.com/firetower-cloud/firetower/commit/41185e76ea2614f8f33f07ad99e1ecb37578d01a))

## [0.57.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.56.3...firetower-v0.57.0) (2026-11-22)


### Features

* an agent can ask for a deletion, and cannot perform one ([33a1e96](https://github.com/firetower-cloud/firetower/commit/33a1e9613cf7f2d74380e19dc2e45a78ecd6c87b))
* **desktop:** the Agent teams screen, the map, and a profile editor with no delegation on it ([e725dc6](https://github.com/firetower-cloud/firetower/commit/e725dc6c9e77049224e38e388a4f755821783af3))
* **desktop:** the team map as a canvas, and one form for the drawer and the profile editor ([42ffd94](https://github.com/firetower-cloud/firetower/commit/42ffd94d2f335e07df4040d9e4d8c660b84c49eb))
* **release:** promote the beta pin without typing a version ([#487](https://github.com/firetower-cloud/firetower/issues/487)) ([513173c](https://github.com/firetower-cloud/firetower/commit/513173ce058cdd3d9e129a9ca0b79af4677b2d9d))
* schedule a team, and say how many agents a run starts ([865fdd8](https://github.com/firetower-cloud/firetower/commit/865fdd896a360b43dea9156de37476581034e8b0))
* **server:** agent teams — delegation as a tree you can see, not a column on a profile ([a557353](https://github.com/firetower-cloud/firetower/commit/a55735338003419218dddef9c9a78655d2af1e76))


### Bug Fixes

* a child is told what it leads, so a team is as deep as it was drawn ([6991308](https://github.com/firetower-cloud/firetower/commit/6991308d51f2c648c4bd96e0332d6f0f3aa99878))
* the deletion question belongs in the conversation, and it is one question ([694f1fe](https://github.com/firetower-cloud/firetower/commit/694f1fe7c81448c8920b0b6d326e364356271e10))

## [0.56.3](https://github.com/firetower-cloud/firetower/compare/firetower-v0.56.2...firetower-v0.56.3) (2026-11-19)


### Bug Fixes

* **updater:** a container that goes while being listed is not a failed upgrade ([81a48ef](https://github.com/firetower-cloud/firetower/commit/81a48ef3893ffa6a1eb4cf1099b605688223a329))
* **updater:** a container that goes while being listed is not a failed upgrade ([5daae7a](https://github.com/firetower-cloud/firetower/commit/5daae7ab3c84e03e004ebf2410df38efbac1478e))

## [0.56.2](https://github.com/firetower-cloud/firetower/compare/firetower-v0.56.1...firetower-v0.56.2) (2026-11-19)


### Bug Fixes

* **updater:** a channel switch moves the updater, and an ordinary upgrade can replace it at all ([7a9ce53](https://github.com/firetower-cloud/firetower/commit/7a9ce539fc4203a3c008e07462e64073949af07c))
* **updater:** the release has to answer to the name the updater's own compose file gives it ([f89ad46](https://github.com/firetower-cloud/firetower/commit/f89ad463356c904c2335777e565f2294087c83da))

## [0.56.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.56.0...firetower-v0.56.1) (2026-11-19)


### Bug Fixes

* **release:** a dispatch cannot name general access, so promotion can ([fd0c102](https://github.com/firetower-cloud/firetower/commit/fd0c1023ee2b9617bdc65e837d581bb95773e092))
* **release:** a dispatch cannot name general access, so promotion can ([46e4ddf](https://github.com/firetower-cloud/firetower/commit/46e4ddf62fa61f733e930ed9d73da76c4387ee3d))
* **updater:** pull the tag the rewritten compose file names, not the container's ([5cd78c7](https://github.com/firetower-cloud/firetower/commit/5cd78c747ec6de3ecbab68ed26673f509adab57b))
* **updater:** pull the tag the rewritten compose file names, not the container's ([5f7cbaa](https://github.com/firetower-cloud/firetower/commit/5f7cbaaac55ae7045abfc2a328d89e3ee8696e75)), closes [#407](https://github.com/firetower-cloud/firetower/issues/407)

## [0.56.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.55.0...firetower-v0.56.0) (2026-11-19)


### Features

* **deploy:** both image lines pinned to the general-access tag ([b791195](https://github.com/firetower-cloud/firetower/commit/b7911959881a7d80c00590b701e73314c2a7a5b9))
* **desktop:** the profile import review, rendering a plan ([cd21ec3](https://github.com/firetower-cloud/firetower/commit/cd21ec3a2bd16d12ce555661610e07d75f2fd8aa))
* drop a folder of profiles and import it end to end ([e366feb](https://github.com/firetower-cloud/firetower/commit/e366feb9e1aae7fd046503c8800668a2c44e53aa))
* **profiles:** a PROFILE.md codec, and export ([98e40ff](https://github.com/firetower-cloud/firetower/commit/98e40ff28a10c87a7fc89db797b5656ac38c727e))
* **profiles:** a PROFILE.md codec, parse and serialize a profile bundle ([ddda0ba](https://github.com/firetower-cloud/firetower/commit/ddda0bac805de560c8a9863bf7cfc79882fb197f))
* **profiles:** a reading says which keys the file wrote, and where ([409db3e](https://github.com/firetower-cloud/firetower/commit/409db3ed2191b73e327dec2e62d0fb56d3c48197))
* **profiles:** export a profile as a PROFILE.md ([db05a7c](https://github.com/firetower-cloud/firetower/commit/db05a7c9aaaed3c5f222c713500c66ae0d556485))
* **release:** a channel manifest naming each channel's version per package ([1059802](https://github.com/firetower-cloud/firetower/commit/10598020a57e2be01dbdef3d9b14cb9409c33e71))
* **release:** a promotion cannot reach the signing material ([dc05aa5](https://github.com/firetower-cloud/firetower/commit/dc05aa5d4bba4034aa177580da3847d82e5ccb70))
* **release:** a version reaches beta on release, and a dispatched workflow promotes it ([e4c445e](https://github.com/firetower-cloud/firetower/commit/e4c445e09aacd57a15ce194bdbd615754dca308f))
* **release:** promote a version to general access by moving pointers ([4d7921c](https://github.com/firetower-cloud/firetower/commit/4d7921cf0a06ad4aa38fbdcfe65299f9cd0bc240))
* **release:** the beta image tag, moved on every release ([3f63ee9](https://github.com/firetower-cloud/firetower/commit/3f63ee9697be6d0808d9b44348ed533e8c6ada65))
* **release:** the desktop publish job writes one channel's address ([aafe66c](https://github.com/firetower-cloud/firetower/commit/aafe66c8ab4d2b426d74e249656d8b7adc3ec8a1))
* **release:** the rolling worker release follows general access ([cf5ba8b](https://github.com/firetower-cloud/firetower/commit/cf5ba8b6230ce7874d2630e3d358b17558cf1543)), closes [#459](https://github.com/firetower-cloud/firetower/issues/459)
* **release:** the rolling worker release follows general access, so a hand-run install is not a beta ([d52d632](https://github.com/firetower-cloud/firetower/commit/d52d63297573a281f3445cfd5277a13e2da08652))
* **server:** a channel manifest that was read and is now gone says so ([7f4dbbe](https://github.com/firetower-cloud/firetower/commit/7f4dbbe0640d11f681c287286a00af4eef2ac7be))
* **server:** a profile carries the key its author gave it ([a2f4c5d](https://github.com/firetower-cloud/firetower/commit/a2f4c5dc01af785fd4b57f86257102127dd3c3fd))
* **server:** an installation knows which channel it is on, serves it, and can be switched ([8a70b9b](https://github.com/firetower-cloud/firetower/commit/8a70b9b0f53b5ec742d9643bdc040829b4fdabda))
* **server:** apply a reviewed drop of profiles, whole or not at all ([d7be6b5](https://github.com/firetower-cloud/firetower/commit/d7be6b52eb667db86dd1c9c51a591ad4cf1df151))
* **server:** the authorize command pins the control plane's own version ([b5ac8a8](https://github.com/firetower-cloud/firetower/commit/b5ac8a8ee2fb6b7d182fe0418d14d02661dc3892))
* **server:** the import plan — classify a dropped folder without writing anything ([3c20de9](https://github.com/firetower-cloud/firetower/commit/3c20de93b3fd85e660670da3f9c1a154c2b6fa45))
* **server:** the import plan — what a dropped folder of profiles would do ([5640a23](https://github.com/firetower-cloud/firetower/commit/5640a230cd67a46e44b6b9ae467b143351fef7d3))
* **server:** the updater says what image each container was created from ([b1aac24](https://github.com/firetower-cloud/firetower/commit/b1aac2427f193682018bc8e690bc714cb63fca81))
* **web:** the Download card offers the general-access pin, not the newest release ([2df1e2b](https://github.com/firetower-cloud/firetower/commit/2df1e2b6f1ef580be682415ebe7c30a414c5af15))
* **web:** the download page serves the general-access build ([30515b6](https://github.com/firetower-cloud/firetower/commit/30515b62120ed25e4e1ca792fe8c452f216edb9d))
* **web:** the permanent hand-install route onto beta, on the Download card ([abf3d7a](https://github.com/firetower-cloud/firetower/commit/abf3d7a07cb41faf7a3ee119f582ae21805e3366)), closes [#450](https://github.com/firetower-cloud/firetower/issues/450)


### Bug Fixes

* `just build` builds the interface under a corepack pnpm ([6bf3e85](https://github.com/firetower-cloud/firetower/commit/6bf3e858f1c70605000c70c3dc98e08f9681cace)), closes [#348](https://github.com/firetower-cloud/firetower/issues/348)
* `just reset` drops the database and leaves worker state alone ([cf570f4](https://github.com/firetower-cloud/firetower/commit/cf570f45da4bd0a6fd2f2504d2858237b569477f))
* `just reset` drops the database and leaves worker state alone ([c139340](https://github.com/firetower-cloud/firetower/commit/c139340cc9cab6f23b2d0a27d421f4e18043e254))
* `just setup` and `just build` under a corepack pnpm, and an updater recipe the docs still name ([129dae0](https://github.com/firetower-cloud/firetower/commit/129dae0e4bb7094da7da4db0b536934ccf127b86))
* `just setup` installs under a corepack pnpm ([f65dfe2](https://github.com/firetower-cloud/firetower/commit/f65dfe2a240c5c9a5509bbea685daef3c79cad1f)), closes [#348](https://github.com/firetower-cloud/firetower/issues/348)
* **access:** name the profile already holding that key when a move refuses ([787ab8b](https://github.com/firetower-cloud/firetower/commit/787ab8be564c3afb2dbf576e8adedbf312fc66a2))
* **ci:** a new optional block with required fields inside is not a breach ([30227ab](https://github.com/firetower-cloud/firetower/commit/30227abd4c67bad672c8c1dae1fa0f8be1f13046))
* **ci:** check query and path parameters, which were never looked at ([bc9c264](https://github.com/firetower-cloud/firetower/commit/bc9c264efcadc6101c6a2137680de32b344b6875))
* **ci:** take the direction from which side of the call the field is on ([680e766](https://github.com/firetower-cloud/firetower/commit/680e7666af322fa0615ddd0ee7e26a2a9d5f2c6e))
* **desktop:** the import review's fixtures are the planner's own output ([a69348c](https://github.com/firetower-cloud/firetower/commit/a69348c9d86b2e1a3be6eab3ac43d6d14a80784e))
* **desktop:** the live Cursor script gets through a fresh server's two gates ([f761dc6](https://github.com/firetower-cloud/firetower/commit/f761dc6a7d5b0f612869417e360b786d66df4bc3))
* five clippy findings a newer toolchain turned into errors ([d38c8ba](https://github.com/firetower-cloud/firetower/commit/d38c8ba8e3d9fe9302596d03a01719c48d2388ef))
* **install:** brace a variable the ellipsis runs straight into ([77447b3](https://github.com/firetower-cloud/firetower/commit/77447b3d448af7deeb9fc350ac76ed1bd976256c))
* **profiles:** a retired machine is still a machine with a name ([6cc469c](https://github.com/firetower-cloud/firetower/commit/6cc469c3ab0b599250baa368756d3c9eef2810c6))
* **profiles:** the stored key is the folder a profile exports into, not its name ([3c6874f](https://github.com/firetower-cloud/firetower/commit/3c6874fd5174ec4dd954cd9eb35067a3f047e0d9))
* **release:** a destroyed manifest is not a fresh repository ([67eb063](https://github.com/firetower-cloud/firetower/commit/67eb063b5aecb0b8d2daf52ab03da2622688ee36))
* **release:** general access is promotion's route, and every address is guarded ([e602315](https://github.com/firetower-cloud/firetower/commit/e60231584a0c7208020625580c1d359df6ebc225))
* **release:** refuse a malformed version before any tag has moved ([a4eb743](https://github.com/firetower-cloud/firetower/commit/a4eb74380d91188ffefe40928aeaf72cb62e3f9d))
* **release:** report two addresses disagreeing when an upload fails ([f9a58e1](https://github.com/firetower-cloud/firetower/commit/f9a58e18b03f5fd9f19d64cf2e2df820caac55e3))
* **release:** validate, stage, and order promotion by each package's readers ([78f89ce](https://github.com/firetower-cloud/firetower/commit/78f89ce90efdb925b32305e4f6fc04ff99e959f3))
* **server:** a backgrounded shell is not a subagent, and never holds a hand-back ([8d32dd1](https://github.com/firetower-cloud/firetower/commit/8d32dd1f3d82979dbdf5755b58d4ec8b808e1ba8))
* **server:** a backgrounded shell is not a subagent, and never holds a hand-back ([522901b](https://github.com/firetower-cloud/firetower/commit/522901b9bcdb3dbf29f5cdeff9eb6932c519e0ff))
* **server:** a document that answered and would not parse is proof one exists ([adea41a](https://github.com/firetower-cloud/firetower/commit/adea41acf56f32e905b853b6ae36821d7446b4e6))
* **server:** a machine removed from the fleet is not one you cannot see ([836edb5](https://github.com/firetower-cloud/firetower/commit/836edb5f300cd56f221ff1bdaba98dea6d257abc))
* **server:** a profile naming itself in `delegates_to` is blocked ([67172f0](https://github.com/firetower-cloud/firetower/commit/67172f0bfcc09bb6a5a976d1662e6d4c08c612fa))
* **server:** a read that cannot be recorded, and one that comes back late, change nothing ([062f99a](https://github.com/firetower-cloud/firetower/commit/062f99aa07144d55ec611474b1f732b9adb58a64))
* **server:** a refusal that names a figure you can tell from the limit, and no warning that argues with its block ([28fdcab](https://github.com/firetower-cloud/firetower/commit/28fdcab84c8ed7ad0a90d539ae108657f361dbc5))
* **server:** a switch takes the version it was checked against, and the manifest is read with a ceiling ([e795f73](https://github.com/firetower-cloud/firetower/commit/e795f73787308054529469a8e83ec9951207ea5d))
* **server:** an import no longer refuses a model the engine accepts ([31c5109](https://github.com/firetower-cloud/firetower/commit/31c51094db47a090a4570b90f2f28eb2409460a5))
* **server:** an import no longer refuses a model the engine accepts ([fb9633c](https://github.com/firetower-cloud/firetower/commit/fb9633c1832594312dd1e87684afb578cb397418))
* **server:** every refusal the import plan can emit says what to do, and a test that cannot be satisfied by a diagnosis ([f6d2af8](https://github.com/firetower-cloud/firetower/commit/f6d2af849e8af4007e23e35e9daf4f4a9b34f907))
* **server:** export reads the stored key, so a round trip stops duplicating QA ([0fb65a6](https://github.com/firetower-cloud/firetower/commit/0fb65a61745a2e4d26e0ce3472300be098e83ae9))
* **server:** four sentences the import plan was getting wrong, and the settings it was not checking ([3cd33e5](https://github.com/firetower-cloud/firetower/commit/3cd33e5df9c45bd6f68172ffdd18b232d06d8920))
* **server:** the channel manifest is published at `channels`, not `channels-latest` ([2e546d7](https://github.com/firetower-cloud/firetower/commit/2e546d7fae8443d218088808e1cd0f08dd1a4b86))
* **server:** the refusal to move backwards says what lifts it ([722b641](https://github.com/firetower-cloud/firetower/commit/722b6418740a7228ce4b5b96d55f205fbf852da3))
* **server:** the tag to fetch is the one the deployment file names, always ([115d7b4](https://github.com/firetower-cloud/firetower/commit/115d7b496a267fc0fd44e4aef496cb2a921b1575))
* the `full` compose profile starts instead of re-entering compose ([5f64377](https://github.com/firetower-cloud/firetower/commit/5f643779ad56052cd7cc0945cdc65d4385571f9c))
* the `full` compose profile starts instead of re-entering compose ([ba58a06](https://github.com/firetower-cloud/firetower/commit/ba58a064c2a6255cae291cbc98ca72d030ac7bef))
* the development stack publishes on loopback, not to the network ([6674236](https://github.com/firetower-cloud/firetower/commit/6674236a83693d868b812b55544ca706893c9fb3))
* **updater:** name a wrong-channel pin as one, and stop advising :latest ([dd377db](https://github.com/firetower-cloud/firetower/commit/dd377dbc9ce180181347f8ec9482ae80756133e7))
* **web:** the beta route's closing line is read, not faded ([bf7a0c5](https://github.com/firetower-cloud/firetower/commit/bf7a0c5eb278b081e13ad3517afb14f4e7306094)), closes [#450](https://github.com/firetower-cloud/firetower/issues/450)
* **web:** the hand-install route says what is true, and what to check ([662254d](https://github.com/firetower-cloud/firetower/commit/662254d69a385a0a2b2f77aee9e15b79ebdc28d2))

## [0.55.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.54.1...firetower-v0.55.0) (2026-11-15)


### Features

* **desktop:** a schedule you create is on ([960722c](https://github.com/firetower-cloud/firetower/commit/960722caef7f57d37fd315ff493fcf3c5d82af14))
* **desktop:** Linux, as an experimental tier ([0720e9d](https://github.com/firetower-cloud/firetower/commit/0720e9dee924685ad9102055706deb53ae4bc051))
* Linux as a released tier, and the white window fixed at its cause ([3b5fa45](https://github.com/firetower-cloud/firetower/commit/3b5fa4542d8dc0c27db9dec54fb70bd11fda1def))
* **schedules:** check out several repositories, and name the machine ([10ad06a](https://github.com/firetower-cloud/firetower/commit/10ad06a5ce38653fa6dcb9a209b49d8a78aff58a))
* **schedules:** edit one, in the sheet that made it ([35a1cc8](https://github.com/firetower-cloud/firetower/commit/35a1cc81a4072bcdf3c2babfa3d1c82db6e021ee))
* **schedules:** page the run history, ten at a time ([118827f](https://github.com/firetower-cloud/firetower/commit/118827f89497e7c5f15bb5c1c0545668f4eb06f3))
* **server:** refuse a launch on a machine that is low on disk ([f8d5b22](https://github.com/firetower-cloud/firetower/commit/f8d5b22d24037653cace0cb306be9a753985c3ed))
* **server:** run an agent on a clock ([0eb398b](https://github.com/firetower-cloud/firetower/commit/0eb398b7cfdbd0e1390edd21333b86df396ac53e))
* **server:** the schedules schema ([6a38198](https://github.com/firetower-cloud/firetower/commit/6a3819814b5c68bf0da1a449ce752fd1b653df92))
* **web:** Linux on the Download card, and three states instead of one ([2360bde](https://github.com/firetower-cloud/firetower/commit/2360bde1d1a31e47cc47204a5ff99cdbb8793dae))


### Bug Fixes

* **ci:** pin the AppImage runtime, the sixth download and the one inside the signature ([f155f20](https://github.com/firetower-cloud/firetower/commit/f155f20e07164673cb1b276c03946f681470c24e))
* **ci:** refuse to advance desktop-latest when its state cannot be read ([267bd7e](https://github.com/firetower-cloud/firetower/commit/267bd7e7cd1909267f10975cf591571279fcd3ba))
* **desktop:** pair each signature to the payload its URL names ([2536ea0](https://github.com/firetower-cloud/firetower/commit/2536ea00f48500db97d0800d33c1f4f924ed564a))
* **desktop:** verify each signature against the payload, not its name ([8cf2fc5](https://github.com/firetower-cloud/firetower/commit/8cf2fc574ec63607c97380203f802fe44b86bde6))
* **schedules:** a deferred teardown re-reads the world before destroying it ([6fc4672](https://github.com/firetower-cloud/firetower/commit/6fc4672e2e9a00d011190bfc29d94ff7eb6344f0))
* **schedules:** a disconnected worker is not a stopped creation ([49c69b4](https://github.com/firetower-cloud/firetower/commit/49c69b467f89ab5d3af1a619d4c968a062b07ee0))
* **schedules:** a finished run says so at once, and gets its words later ([00fb837](https://github.com/firetower-cloud/firetower/commit/00fb83752eadcde8427daff4e0d66da48dd06e52))
* **schedules:** a launch permit waits for an acknowledgement, not a reading ([550479e](https://github.com/firetower-cloud/firetower/commit/550479e1a62a0d2f631ac5004a4aa9f73ca1b9c9))
* **schedules:** a refusal reason is a sentence this feature will put its name to ([1cad66b](https://github.com/firetower-cloud/firetower/commit/1cad66bf7e4b2b20fc67dbafb4a4bddf83876276))
* **schedules:** a teardown is claimed, not decided ([c5316bb](https://github.com/firetower-cloud/firetower/commit/c5316bb5629b11238770455b0800e337a69efdef))
* **schedules:** an approved skill set is delivered or the run does not start ([b273d42](https://github.com/firetower-cloud/firetower/commit/b273d421f83569a12803ae7b30097abbc8ab85d1))
* **schedules:** the launch cap is a throttle past the creation wait, and says so ([e1466ef](https://github.com/firetower-cloud/firetower/commit/e1466ef51949ed847da0fb284d5daf59cfe18945))
* **server:** a failed disk probe is not a full disk ([fbe7634](https://github.com/firetower-cloud/firetower/commit/fbe7634731b70ebdb9448553ff60155316246afb))
* **server:** a pause lands before the run the sweep was about to start ([a34a8f8](https://github.com/firetower-cloud/firetower/commit/a34a8f8a4a0ed55fc35a01ca7d84d2125bd1d313))
* **server:** a place holds still while it decides whether it is finished ([9347db6](https://github.com/firetower-cloud/firetower/commit/9347db6d6b3f1bd464371e5900ecd2354cdf3aaa))
* **server:** a run stops offering a workspace reclaim has purged ([48f33a9](https://github.com/firetower-cloud/firetower/commit/48f33a928d80bc344c83dbab0564f5c07d9ad407))
* **server:** a schedule cannot be left to pick a subscription later ([d67201f](https://github.com/firetower-cloud/firetower/commit/d67201fa2be458aa6ee1a9e4ae69d17a67da18a3))
* **server:** a scheduled launch inherits nothing a person picked later ([89ca42d](https://github.com/firetower-cloud/firetower/commit/89ca42d3963745d83090fbb0b5b92dbaf3304ca6))
* **server:** a shared profile cannot rewrite an approved schedule ([3b648dd](https://github.com/firetower-cloud/firetower/commit/3b648ddbf80c7dceb5e072bc62a48aa949b002a5))
* **server:** a workspace whose first agent has ended can still be ended ([934af93](https://github.com/firetower-cloud/firetower/commit/934af93d64abe6db33d5758a9b6905db2f0a9f40))
* **server:** a workspace with no sessions left in it is reclaimed ([77d31ed](https://github.com/firetower-cloud/firetower/commit/77d31ed7b9ef0973dc3ab2737b90fee2b3a1d16e))
* **server:** an approved skill that cannot be delivered stops the run ([8e4c668](https://github.com/firetower-cloud/firetower/commit/8e4c668638054428b200dcb73aa80172d18e2dec))
* **server:** an unattended run is not given the machine's git identity ([def3217](https://github.com/firetower-cloud/firetower/commit/def3217dcd1f7ff2dbfb22492b05cc0a7f23591f))
* **server:** approve a schedule in one statement, or not at all ([81f47f3](https://github.com/firetower-cloud/firetower/commit/81f47f3955c1c1f58d67560923eb9242a9a1fb06))
* **server:** approving says which revision was read ([21d0507](https://github.com/firetower-cloud/firetower/commit/21d0507827cded745cc19680ddecc7e30b29ea15))
* **server:** ask the engine whether a subscription is needed, not a flag ([976f6ca](https://github.com/firetower-cloud/firetower/commit/976f6caf0c4da1c823fb45a4f007750943f78fcc))
* **server:** check a schedule against the engine that will actually run ([3fd4c6e](https://github.com/firetower-cloud/firetower/commit/3fd4c6ec87fd1b96b2a6dae3f690f078e34290be))
* **server:** hold a launch permit until the worker has the workspace ([01c0e71](https://github.com/firetower-cloud/firetower/commit/01c0e71cc5e885ce8b312a8b73cb8800bc6fea85))
* **server:** hold a schedule's fences to the catalogue, not its model ([fdc958f](https://github.com/firetower-cloud/firetower/commit/fdc958fba699e27b9f14d9a54b4d90c34faa2007))
* **server:** look a repository up as the person who named it ([6ea768f](https://github.com/firetower-cloud/firetower/commit/6ea768fa2f797835f29a34d32fc929285deff3ed))
* **server:** refuse a scheduled run on a transport that cannot carry the owner ([0b4eed7](https://github.com/firetower-cloud/firetower/commit/0b4eed73317e58bb0aaf9131700a3eacacc02a7d))
* **server:** Run now works on a schedule somebody paused ([8f7ceb3](https://github.com/firetower-cloud/firetower/commit/8f7ceb35d9876afb760a6c4707d34d6c29c95439))
* **server:** say when a machine is too small rather than low on disk ([17e41c2](https://github.com/firetower-cloud/firetower/commit/17e41c23b464503cd6a701b604e973c62d89291a))
* **server:** the launch cap bounds the machine it actually lands on ([bd8644c](https://github.com/firetower-cloud/firetower/commit/bd8644c2292a1a36fe86a130285d270abc258975))
* **server:** two assertions this branch wrote fail clippy ([80b2cf8](https://github.com/firetower-cloud/firetower/commit/80b2cf8f75012a25eb1c87c38dae039b73f528ed))
* **web:** keep On Linux when the release lookup failed ([652bcf6](https://github.com/firetower-cloud/firetower/commit/652bcf6f3682da3cefb11ae5e7a38fe24eb2878a))
* **worker:** quote the helper path in the askpass bridge ([3ec3285](https://github.com/firetower-cloud/firetower/commit/3ec328505303492462141d4724ffd87a7c3a6289))
* **worker:** say why an agent did not start ([29eecd0](https://github.com/firetower-cloud/firetower/commit/29eecd0caa2e0eb0f3d08af41bfad547c4d944dd))

## [0.54.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.54.0...firetower-v0.54.1) (2026-11-11)


### Bug Fixes

* **desktop:** reduce inner padding in the macOS app icon ([33705d9](https://github.com/firetower-cloud/firetower/commit/33705d94f7ad6c62d0a37d195a12e1b890e9f7d2))
* **web:** a child workspace nests under its lead again ([9e2867a](https://github.com/firetower-cloud/firetower/commit/9e2867ad6c96944e9853eb461f0eacfe125b5507))

## [0.54.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.53.1...firetower-v0.54.0) (2026-11-10)


### Features

* a lead re-routes a child that ran out of allowance ([7bba0e1](https://github.com/firetower-cloud/firetower/commit/7bba0e1dfc86748f0998afb78b9db9679ca01118))
* a lead re-routes a child that ran out of allowance (recovers [#285](https://github.com/firetower-cloud/firetower/issues/285)) ([ba6f1b9](https://github.com/firetower-cloud/firetower/commit/ba6f1b9bb02d0c98ced249b9f7e89280d6f82ba5))
* **desktop:** the profile editor says which fields are open ([5e77d8d](https://github.com/firetower-cloud/firetower/commit/5e77d8d5628d51b0ce82c1f34dc89e94ab55e976))
* **server:** a lead may move a spent child onto another subscription ([20473f4](https://github.com/firetower-cloud/firetower/commit/20473f4e381099e403de32c466baa284f0bac0a2))
* **server:** a profile may leave its engine, machine and placement open ([3a29533](https://github.com/firetower-cloud/firetower/commit/3a29533412e417fd4edc163660a6d93cffeb079c))
* **server:** a profile says what may happen when a child runs out ([92370cf](https://github.com/firetower-cloud/firetower/commit/92370cfc665e4fedf13abd0aead3a3e6e19608fb))
* **server:** an agent can read a whole profile, and write one back ([e53f199](https://github.com/firetower-cloud/firetower/commit/e53f19911d7a0b105688460bafe52fec80144a26))
* **server:** list_compute, and the prose that said a pin always wins ([141a82b](https://github.com/firetower-cloud/firetower/commit/141a82b407fcb67344d54636afae9c92dc5e59b5))
* **server:** pick a machine that can run the engine, and say so when none can ([1937162](https://github.com/firetower-cloud/firetower/commit/1937162ad1c35663a300a0a9278bba15ae82dfe7))


### Bug Fixes

* **brand:** align the README and app icons with the new identity ([ff28a25](https://github.com/firetower-cloud/firetower/commit/ff28a254451835c380b516a9dc8911f5817d9b6e))
* **server:** an unknown machine is refused by name, not dumped as a 500 ([065df60](https://github.com/firetower-cloud/firetower/commit/065df604aba5e1e4c98bbba5d623f7e7efbca5b0))
* **server:** neither of two profiles of one name is read or overwritten ([eb8e8d2](https://github.com/firetower-cloud/firetower/commit/eb8e8d2b0a02d069eb620ce5d88ca2f0d663b92b))
* **server:** neither of two profiles sharing a name, rather than a guess ([44a016e](https://github.com/firetower-cloud/firetower/commit/44a016e3312262cd656769403f08680098b16251))
* **server:** spawn resolves a profile name the same way as the other three ([e32b939](https://github.com/firetower-cloud/firetower/commit/e32b93953d7a864899a931603a8ccc7b255c8e7c))

## [0.53.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.53.0...firetower-v0.53.1) (2026-11-09)


### Bug Fixes

* **server:** an account that ran out is left mid-turn, with its question unanswered ([19c0300](https://github.com/firetower-cloud/firetower/commit/19c0300562ad2b8954443f8205d1c438916aedbf))

## [0.53.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.52.0...firetower-v0.53.0) (2026-11-09)


### Features

* a profile's skills are the union of three sources, not an intersection ([a828d21](https://github.com/firetower-cloud/firetower/commit/a828d215ff667cec16a19184c7ba5f6f0105b85a))


### Bug Fixes

* **mobile:** QA's three real defects — a frozen scrim, dead flows, dim under AA ([6968dbe](https://github.com/firetower-cloud/firetower/commit/6968dbeb3f62af2b53987b39361b772564cad652))
* **server:** an agent writes a skill under its owner's access, and under review ([3c02eaf](https://github.com/firetower-cloud/firetower/commit/3c02eaf60088299818b5309ec95068fc9102b9b2))

## [0.52.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.51.0...firetower-v0.52.0) (2026-11-08)


### Features

* **design:** light and dark, from one sheet ([adc1bf6](https://github.com/firetower-cloud/firetower/commit/adc1bf61fde6e5b2ba3c0c13432d2a2ca5f22265))
* **desktop:** ⌘K opens the palette, which existed and was reachable by nothing ([6e3f926](https://github.com/firetower-cloud/firetower/commit/6e3f9267554fc9bef076209b167d5a8f7247ea9d))
* **desktop:** one authority, every neutral at R = G, and a tab that forgot the page ([74f48cf](https://github.com/firetower-cloud/firetower/commit/74f48cfd834ea76f3bd669d44bdda15a25012135))
* **desktop:** the home, and one pixel on everything under 28 ([93762ef](https://github.com/firetower-cloud/firetower/commit/93762ef910d18f77c97a9daac23027c60cd32202))
* **server:** no cap on how many children a lead starts ([187709e](https://github.com/firetower-cloud/firetower/commit/187709ecfad3fb18d54eb54799428dca2c22953f))
* **server:** no cap on how many children a lead starts ([05726cb](https://github.com/firetower-cloud/firetower/commit/05726cbdaa76cc9b6232c605eef7a74c54e38e5a))


### Bug Fixes

* **desktop:** a server's mark never moves ([f6b67d1](https://github.com/firetower-cloud/firetower/commit/f6b67d1cdb1d67c6c3c155f870397d959f2f80e0))
* healthy sessions no longer report that their agent is not running ([348418a](https://github.com/firetower-cloud/firetower/commit/348418aab400a55c8ddf136a80c0b6cfa34f37c0))
* **server:** a child's hand-back that never arrived is held again ([579698f](https://github.com/firetower-cloud/firetower/commit/579698fb36bb16ad285534dc6a4106faddd5621f))
* **server:** one child's result in flight to a lead at a time ([7d7f684](https://github.com/firetower-cloud/firetower/commit/7d7f6848ca787e79642636eb70af7aeaa0f76363))
* **style:** check-style looks at desktop/src, and the nine it finds ([588e34e](https://github.com/firetower-cloud/firetower/commit/588e34eb6a1a6c85bafd7366c98f38b4c1cfbed8))
* **worker:** a message to an agent waits off the read loop, in its session's order ([31253fa](https://github.com/firetower-cloud/firetower/commit/31253fa7fb01b278305097b9eac8d69ac7fbabf9))
* **worker:** a pane that cannot join its cgroup says nothing about it ([3a82123](https://github.com/firetower-cloud/firetower/commit/3a821239d871389e09151c17cb08a89fbd8446f2))
* **worker:** a session's shell no longer answers for its agent ([8b850b0](https://github.com/firetower-cloud/firetower/commit/8b850b02931aa7a2e9a84fc439919f95fd13608d))
* **worker:** what a failed send says upward carries no path ([5be6bda](https://github.com/firetower-cloud/firetower/commit/5be6bdad456d3b3ee002d10fc5896e2f1b8c494a))

## [0.51.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.50.0...firetower-v0.51.0) (2026-11-05)


### Features

* **desktop:** drop the island from both platforms ([e57d065](https://github.com/firetower-cloud/firetower/commit/e57d0655c7182d7ee98079811a9aaa20b1205a58))


### Bug Fixes

* **worker:** a profile's system prompt no longer rides the tmux command line ([b09b4d8](https://github.com/firetower-cloud/firetower/commit/b09b4d8fb9b6ce3689acca17bf1386c79d20bbb6))
* **worker:** move profile system prompts off the tmux command line ([720c920](https://github.com/firetower-cloud/firetower/commit/720c920467a31eb8c0a6b69b4b0551f86fea1cca))

## [0.50.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.49.0...firetower-v0.50.0) (2026-11-05)


### Features

* a lead waits on its children, and ends with them ([a29b325](https://github.com/firetower-cloud/firetower/commit/a29b32504f039d90299b915c1a9993a34056bbc2))
* a nested child shows just its own name in the rail ([8647aba](https://github.com/firetower-cloud/firetower/commit/8647abaf350ec71944a23f715cfe9843300c00ec))
* a session can start children, and hear back from them ([3b6921c](https://github.com/firetower-cloud/firetower/commit/3b6921c8e1112e52dfb11b44815f36c084c846d9))
* **artifacts:** a page of the application looks like the application ([0844387](https://github.com/firetower-cloud/firetower/commit/08443873e7ab3afb85647ff520a0899b86672978))
* **artifacts:** a page of the application looks like the application ([3b6296b](https://github.com/firetower-cloud/firetower/commit/3b6296b302aa79fda36080cf6b15110a9dcae284))
* call the saved kinds "Subagents" in the interface ([cad6dc5](https://github.com/firetower-cloud/firetower/commit/cad6dc5a3463e022e160b6c26a70f7ddcd643f15))
* draw a relayed agent message as a card, not a bubble from you ([a302b84](https://github.com/firetower-cloud/firetower/commit/a302b844440bb501cf03d3c20f631d7dc567a408))
* roles — a saved kind of agent a lead can start by name ([21ab82f](https://github.com/firetower-cloud/firetower/commit/21ab82f4d1f3ef4117e7b8188757fb764dbe47c0))


### Bug Fixes

* end a lead's children only once ending is certain ([e282e70](https://github.com/firetower-cloud/firetower/commit/e282e701ef914ebac3f7cdaf1acc880f8e6b6c59))

## [0.49.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.48.0...firetower-v0.49.0) (2026-10-28)


### Features

* **artifacts:** find in an artifact with ⌘F ([f8852b6](https://github.com/firetower-cloud/firetower/commit/f8852b6569c021612309e49aac5877919b5113ff))
* **artifacts:** find in an artifact with ⌘F ([1c80e14](https://github.com/firetower-cloud/firetower/commit/1c80e14bdf5301de3b50341869e6dfc5b8a61496))
* **artifacts:** mention an artifact in a conversation ([9c60050](https://github.com/firetower-cloud/firetower/commit/9c600508c7f613cdf19100687a793cbf1a1ddc8b))
* **artifacts:** mention an artifact in a conversation ([61821a2](https://github.com/firetower-cloud/firetower/commit/61821a20552dfd9c656fca26b3eed403119a0b4e))
* **codex:** add an Auto permission mode, and fix a saved sandbox wedging startup ([fd8d00b](https://github.com/firetower-cloud/firetower/commit/fd8d00b7dcf17a042f340f06129785ce8fb5b9cd))
* **codex:** add an Auto permission mode, and stop a saved sandbox wedging startup ([2be7b98](https://github.com/firetower-cloud/firetower/commit/2be7b98db9a8ee97d6eb8e5ebb997b2b4dff61e5))

## [0.48.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.47.0...firetower-v0.48.0) (2026-10-26)


### Features

* **artifacts:** photograph on Windows, and fall back when it cannot ([79a6aa1](https://github.com/firetower-cloud/firetower/commit/79a6aa179957e65f618a3e97c31ee1345dd34140))


### Performance Improvements

* **artifacts:** photograph a thumbnail instead of running one ([3b0ab1b](https://github.com/firetower-cloud/firetower/commit/3b0ab1bc6bcf4c675a798957b3fdc35bd56f82de))

## [0.47.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.46.0...firetower-v0.47.0) (2026-10-25)


### Features

* artifacts — a page an agent made, published, read and annotated ([663bb1d](https://github.com/firetower-cloud/firetower/commit/663bb1de95012313ec54ac0240343992e054aa03))
* artifacts — stored pages served at a signed name ([3f948f5](https://github.com/firetower-cloud/firetower/commit/3f948f5888f190f50a39ad2a8d9b8221f09f6f90))
* **artifacts:** a menu on each tile — copy link, download, delete ([892a46b](https://github.com/firetower-cloud/firetower/commit/892a46bcbf819d63bed3c1d2764939e252e054ef))
* **artifacts:** point the workspace guide at whatever skill is installed ([caa32f9](https://github.com/firetower-cloud/firetower/commit/caa32f9efabc51041f6f098371d86d372abe034b))
* **artifacts:** publish, serve, read and file a page an agent made ([70ffc76](https://github.com/firetower-cloud/firetower/commit/70ffc761ffc61e8c322975e4dc8d47b9012f0e42))
* **artifacts:** rename one by clicking its title ([cce194d](https://github.com/firetower-cloud/firetower/commit/cce194d90b410fd25686cfe24d6e5eb8c025dab7))
* Cursor Agent through ACP, onto current main ([934a113](https://github.com/firetower-cloud/firetower/commit/934a113bf1240a301a2ff050ef63776190e0006f))
* cut the ledger by agent, and stop filing a setting under models ([49819a6](https://github.com/firetower-cloud/firetower/commit/49819a6bf674bb99a4004223414137319ef54e2d))
* hand the vault's GitHub token to gh in a workspace ([5cb3d14](https://github.com/firetower-cloud/firetower/commit/5cb3d148767921ed07d6d55abbe579045cf0283e))
* hand the vault's GitHub token to gh in a workspace ([14d8908](https://github.com/firetower-cloud/firetower/commit/14d8908032b9a7bdb56cbeeab39e41cab687130a))
* let Cursor say it is out of date, and be updated like the others ([e76a112](https://github.com/firetower-cloud/firetower/commit/e76a11266c5f6dba0bbbead376f29009a04441d8))
* **skills:** Firetower ships its own, starting with firetower-artifacts ([9336313](https://github.com/firetower-cloud/firetower/commit/93363133e7643e48a351ef84965b5e31712b3f2c))
* workspaces without a repository ([a08e09a](https://github.com/firetower-cloud/firetower/commit/a08e09adadd94a2abb2cf9e31e2dfd7ea1bfd2f0))


### Bug Fixes

* **artifacts:** keep provenance with the session that made it, and anchor ([3e2d8e2](https://github.com/firetower-cloud/firetower/commit/3e2d8e2cff4dfe460fca8fe691cc31eecb0fcae0))
* **artifacts:** place the card by log line, not by searching for its name ([dc21528](https://github.com/firetower-cloud/firetower/commit/dc215282ed2959021b31f2946237994ba7636b07))
* **artifacts:** tell the agent in the system prompt, not only in a file ([d29ad2f](https://github.com/firetower-cloud/firetower/commit/d29ad2fac79af8f9423c4585c04573997294e339))
* Cursor's own mark, not a hexagon that belonged to nobody ([1bd751b](https://github.com/firetower-cloud/firetower/commit/1bd751b21febfa431549311dfe043be79d3515b3))
* record an ACP turn that reported nothing, not only one with a gauge ([c339ebb](https://github.com/firetower-cloud/firetower/commit/c339ebb8e8f4a5f4fdca011b73b02e9ee92ad11e))
* **skills:** a built-in says it is on, and the switch stops lying ([eb11cec](https://github.com/firetower-cloud/firetower/commit/eb11cec670f73fcb28496b1e722eb21c670b5cf4))
* **skills:** a built-in's default is a default, not a lock ([3817b3b](https://github.com/firetower-cloud/firetower/commit/3817b3bc8c137d633f0e174cd43a577f8f6259d5))
* **telemetry:** deliver the newest day first, and let the outbox settle ([015082f](https://github.com/firetower-cloud/firetower/commit/015082fd9533c933b96d045affca618b29c76d64))
* **telemetry:** deliver the newest day first, and let the outbox settle ([95cf579](https://github.com/firetower-cloud/firetower/commit/95cf57990253a129a50ef3d21423ed3ab73fada3))

## [0.46.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.45.0...firetower-v0.46.0) (2026-10-20)


### Features

* support empty repositories ([f7c9f97](https://github.com/firetower-cloud/firetower/commit/f7c9f975ec67ff8c8ce17abc476cab649bfda881))
* **telemetry:** ask before it is switched off, and make it typed ([4a145e7](https://github.com/firetower-cloud/firetower/commit/4a145e7aaa1022678a808f6c7b25f3f549884df4))
* **telemetry:** compute a daily digest into an outbox ([f63dc8d](https://github.com/firetower-cloud/firetower/commit/f63dc8d346a6f262b09095bf61be1806ad898f40))
* **telemetry:** opt-out daily usage reporting ([5a32494](https://github.com/firetower-cloud/firetower/commit/5a324947de49e54293e8d02e6707bdf1f35d8af5))
* **telemetry:** serve the outbox, add the switch, and carry digests ([65b1355](https://github.com/firetower-cloud/firetower/commit/65b1355b9251630489860589330519193efebb64))
* work on a repository that has no commits yet ([b0f68c8](https://github.com/firetower-cloud/firetower/commit/b0f68c8f29d16b0ddd2418db66dd719fe07a7aa1))


### Bug Fixes

* **skills:** parse block scalars and close injection gaps ([4abe966](https://github.com/firetower-cloud/firetower/commit/4abe966345b5a1fe47fb162f461ed3c155202201))
* **skills:** parse block scalars and close injection gaps ([cf1760d](https://github.com/firetower-cloud/firetower/commit/cf1760d8d9445b81f615ad2bcee85b6c31f44c0b))
* **telemetry:** no automatic sweep in development ([a1ce6c4](https://github.com/firetower-cloud/firetower/commit/a1ce6c481baccb8f5cc6305f37b0a1d5ee78661a))

## [0.45.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.44.0...firetower-v0.45.0) (2026-10-11)


### Features

* a second level for every grouping, not only for person ([4569be3](https://github.com/firetower-cloud/firetower/commit/4569be3ed7b64b1a75efbbf610e39eb4c0c15c16))
* ask Kimi what its plan has left, since ACP will not say ([573ba75](https://github.com/firetower-cloud/firetower/commit/573ba75b69a06e8fabb1712eb0c6f3f774883d44))
* bill an ACP turn by asking the agent what the session has spent ([9cbc43f](https://github.com/firetower-cloud/firetower/commit/9cbc43f2354a124535bf73a2ec68bf9e21501efa))
* consumption tracking for agent usage across models ([524c1e8](https://github.com/firetower-cloud/firetower/commit/524c1e8aeca08b771ca6bb9daae67bd71f20d153))
* count tasks, and show four figures in the order asked for ([80d3e13](https://github.com/firetower-cloud/firetower/commit/80d3e13b7f4faaddff22ad4da0dc125a63fe2612))
* name a per-model window properly when one turns up ([44d9488](https://github.com/firetower-cloud/firetower/commit/44d9488cc65ba6e257ae4328d691da864f52de3b))
* name the provider and the folder beside each subscription ([50bf3a8](https://github.com/firetower-cloud/firetower/commit/50bf3a80bb5017900930cbd093475ccc79ffca53))
* one heading per subscription in Limits, not one per window ([32eb669](https://github.com/firetower-cloud/firetower/commit/32eb66903793feb9c7144bb70ddda04bbcff61c5))
* put the breakdown behind the headline rather than under it ([992112f](https://github.com/firetower-cloud/firetower/commit/992112fd146946bee2a329f10a668862608c54b3))
* read what ACP says about usage, and refuse to invent the rest ([8b4c746](https://github.com/firetower-cloud/firetower/commit/8b4c746377e2572197cc9b36ec98dda78ec0689b))
* say when a turn's agent reported no tokens, instead of hiding it ([e18b849](https://github.com/firetower-cloud/firetower/commit/e18b849387e796d30d59b8bf00e39b7682f72b83))
* show what the headline is made of, under the headline ([fcd69ea](https://github.com/firetower-cloud/firetower/commit/fcd69eadaeb24a7e292395928451c136a6e82a9a))
* take cost off the page, and stop naming agents in a note that goes stale ([12853f2](https://github.com/firetower-cloud/firetower/commit/12853f282971c2e0290ba7e10a3f21b0722eb379))
* take the quota poll off the turn's path, and say the numbers properly ([245db10](https://github.com/firetower-cloud/firetower/commit/245db10d5574a669f317b9c20ce41725cb9abe57))
* three figures under the chart, not one ([c10d773](https://github.com/firetower-cloud/firetower/commit/c10d7732b3a39ccf5790ec7e6e33a798e672cb13))


### Bug Fixes

* a turn that reached no model is not a turn that succeeded ([ea31f57](https://github.com/firetower-cloud/firetower/commit/ea31f5787b566a0922f55a5cb5de77f248ba09a4))
* bill a Codex turn to the model it said it was running ([78d1e9c](https://github.com/firetower-cloud/firetower/commit/78d1e9ce81ffa7006c50144728029ba751503e43))
* bill each turn for its own tokens, not the session's running total ([d8d46c4](https://github.com/firetower-cloud/firetower/commit/d8d46c4e6faa6fec0878f7ad811df11e8d32e8d5))
* do not vault a Kimi credential before Kimi has written one ([31af1f6](https://github.com/firetower-cloud/firetower/commit/31af1f6855d1c7ef3446055e973d065fd4f5d316))
* keep the credential an agent rotated, or it works exactly once ([ff54aec](https://github.com/firetower-cloud/firetower/commit/ff54aec2e41a8596969cac707ffdc4983533e712))
* make the branch pass the checks it was failing ([9b58e93](https://github.com/firetower-cloud/firetower/commit/9b58e9392744ec0028566330c32a59b6f23ec99e))
* make the usage page pass the lint it has been failing all along ([2921079](https://github.com/firetower-cloud/firetower/commit/29210793db24e7fe41336f8594c77b299d6fbcb6))
* read every window Claude reports, and how full each one is ([7d4dff9](https://github.com/firetower-cloud/firetower/commit/7d4dff9e37f436a76d4c536870b45232ac58db3b))

## [0.44.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.43.0...firetower-v0.44.0) (2026-10-06)


### Features

* implement skills system end-to-end ([#208](https://github.com/firetower-cloud/firetower/issues/208)) ([a33e558](https://github.com/firetower-cloud/firetower/commit/a33e558119d58e984d7a5f5beea6f82e9368c572))

## [0.43.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.42.0...firetower-v0.43.0) (2026-10-03)


### Features

* **access:** a machine is somebody's, including the ones already here ([6b060d0](https://github.com/firetower-cloud/firetower/commit/6b060d0f768fa5da69ea90f116d16ab5fcb05125))
* **access:** a place can be shared; a conversation cannot ([4410cdd](https://github.com/firetower-cloud/firetower/commit/4410cdd18d55e8179ef336c963d84226dbccd955))
* **access:** an API key a team shares, and a subscription that comes home ([e2b76e3](https://github.com/firetower-cloud/firetower/commit/e2b76e3d9389c1da48389d78e54318c57b018ee7))
* **access:** exceptions, so one person can be let into one thing ([28ca0c7](https://github.com/firetower-cloud/firetower/commit/28ca0c76c61a564f9282d0b1371067f26c7d83c7))
* **access:** nothing of theirs is swept unseen ([9a22677](https://github.com/firetower-cloud/firetower/commit/9a226773273db3d17d39bb07bd8a5ed548bd69bd))
* **access:** one identity table, so a slug is never issued twice ([0a56334](https://github.com/firetower-cloud/firetower/commit/0a56334089801bc9457899dc6ce9bd2ef5d4cd5d))
* **access:** people, teams and directories, over paths ([07a371d](https://github.com/firetower-cloud/firetower/commit/07a371d15c85191b2c038ba1a724999d3e329d68))
* **access:** the reads and writes the sharing sheet needs ([5367dea](https://github.com/firetower-cloud/firetower/commit/5367dea9013a6d26ee344d002875feda685c7950))
* **access:** what is somebody's own, nobody else can be given ([048e2fb](https://github.com/firetower-cloud/firetower/commit/048e2fbb05141748db4fd1ef1e09dcff7b048f6c))
* **access:** what one person reaches, for deciding about them ([8ff7cc2](https://github.com/firetower-cloud/firetower/commit/8ff7cc2c08d5b44e59f63e0115148e02f06039f9))
* **access:** what somebody administers, and what they made and left behind ([2983227](https://github.com/firetower-cloud/firetower/commit/29832276ca0f743f71f62077d767c3b0f48d76cf))
* **auth:** passwords are replaced on the web, and only there ([b035698](https://github.com/firetower-cloud/firetower/commit/b035698532284f1b0299a10d59bcd67cdbcb5057))
* **desktop:** one sharing sheet for everything, not just workspaces ([92368ff](https://github.com/firetower-cloud/firetower/commit/92368ff7940d04209ab9ed28c39a159ebb5986c2))
* **desktop:** the sharing sheet, and directories you can make from here ([3ad8318](https://github.com/firetower-cloud/firetower/commit/3ad8318e3b22e495fa211346d94edb5c1d26822a))
* **mutliplayer:** comprehensive support for permissions and multi accounts ([a5a1f42](https://github.com/firetower-cloud/firetower/commit/a5a1f42b40845628b9f72936a61006bf4a6d27bb))
* **organization:** everybody added from now on has an email ([542fa3e](https://github.com/firetower-cloud/firetower/commit/542fa3e0d53fa5082c7a9502cdec97b304d7d9b8))
* remember agent settings per session ([#206](https://github.com/firetower-cloud/firetower/issues/206)) ([f24c902](https://github.com/firetower-cloud/firetower/commit/f24c902e699d3f5cd4a29155a697029e134ca392))
* **repos:** a repository belongs to whoever connected it ([7d9ef1f](https://github.com/firetower-cloud/firetower/commit/7d9ef1f8f8e44f3fca00f7c385b391dae9e1ed87))
* **sessions:** ending an agent ends that agent ([0599977](https://github.com/firetower-cloud/firetower/commit/05999778d46d35b36b1faab5d6c46c1ad370e8f5))
* **updates:** reading is not upgrading, and a machine is its administrator's ([1bf125a](https://github.com/firetower-cloud/firetower/commit/1bf125a1ba85b4367b520f25ba4de0d8007f548c))
* **web:** decide what happens to somebody's work before they go ([c7c92ff](https://github.com/firetower-cloud/firetower/commit/c7c92ff761e6a4784201f0325ccf5fe8cc5148ad))
* **web:** the People actions ask first ([3b2fc83](https://github.com/firetower-cloud/firetower/commit/3b2fc83dc09734f15895d3fed98e7ef06a2547fb))


### Bug Fixes

* **access:** a secret is addressed by its whole key, owner included ([d8f2b6d](https://github.com/firetower-cloud/firetower/commit/d8f2b6d5087a004735991927f31d8e828c101d06))
* **access:** a viewer may read a session and may not steer it ([1853117](https://github.com/firetower-cloud/firetower/commit/1853117246d06314e4cd7e39bf63a603b861bde4))
* **access:** an agent account's path is a path, not raw ltree text ([d521640](https://github.com/firetower-cloud/firetower/commit/d52164079185dc6cdd76da383d2ff684d469841c))
* **access:** filing one secret no longer files its namesakes ([b219200](https://github.com/firetower-cloud/firetower/commit/b219200b15bc27e6ff145876af22c3d89255e22f))
* **access:** something filed nowhere says so, rather than failing to decode ([f6d3030](https://github.com/firetower-cloud/firetower/commit/f6d3030855bb604136f0b624f5ed58b30b861eae))
* an agent added to a workspace inherits its checkouts, and a chip that ends everything says so ([d11aae3](https://github.com/firetower-cloud/firetower/commit/d11aae351c7d14657f550b4afaef42c1b11af195))
* **composer:** controls that fit, and no box for a viewer ([7cf8a0f](https://github.com/firetower-cloud/firetower/commit/7cf8a0f231b65e0108800f73b9602a35f57eca71))
* **hosts:** a machine is somebody's, and these endpoints now know it ([427f47c](https://github.com/firetower-cloud/firetower/commit/427f47c88f936f49c6f305b5ec8f0efe0c0da581))
* **migrations:** an upgrade must survive two accounts on one mailbox ([0c3791a](https://github.com/firetower-cloud/firetower/commit/0c3791a9d2cf388bad69e9d39dec7773937444b8))
* **providers:** the application is only offered to whoever may set it ([8d12907](https://github.com/firetower-cloud/firetower/commit/8d129077b3a678b794d5b1ca379a62c445c8a9ba))
* **web:** a real picker, and it says what it does ([f4cb567](https://github.com/firetower-cloud/firetower/commit/f4cb5671b933be4c7b84e6d755e8a5cf22087a50))
* **web:** copying the password actually copies it ([c9d4d04](https://github.com/firetower-cloud/firetower/commit/c9d4d0470d99393761ec358d039d29d92cec9d93))
* **web:** say less, and only what is true ([551d6e7](https://github.com/firetower-cloud/firetower/commit/551d6e7f28b488e2a84d5716e68d8e549b0007fa))
* **web:** the copy button answers, and sits beside the eye ([83843c2](https://github.com/firetower-cloud/firetower/commit/83843c24a6638050c8e5453faa2f229d3912d81c))
* **web:** the destroyed rows show where they are filed ([3087baf](https://github.com/firetower-cloud/firetower/commit/3087baf1b10b3a03a2169185b054b954cb3ed8cc))
* **web:** the sign-in link comes from the server, not from the tab ([5c4e4c8](https://github.com/firetower-cloud/firetower/commit/5c4e4c88ff5bc00d8411fe823a3ce3676e0585f2))


### Performance Improvements

* optimize inspector diff by capping patches and querying names ([#205](https://github.com/firetower-cloud/firetower/issues/205)) ([4b023f3](https://github.com/firetower-cloud/firetower/commit/4b023f3d726e7eb1daf852e3fdf995ce0a24d883))

## [0.42.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.41.1...firetower-v0.42.0) (2026-09-27)


### Features

* add repository connection from mobile app ([6456147](https://github.com/firetower-cloud/firetower/commit/6456147ed07fcbf974b8b3bda08b8a2bcfeae395))
* add repository connection from mobile app ([b824734](https://github.com/firetower-cloud/firetower/commit/b824734b66d78959a5b277d28ecbb176434d0500))
* **subagents:** add Codex support and defer turn completion for ([48bf029](https://github.com/firetower-cloud/firetower/commit/48bf029867d697d06cd64c541d1cafb098e2a574))
* **subagents:** add Codex support and defer turn completion for ([ff1d776](https://github.com/firetower-cloud/firetower/commit/ff1d77667b6ba1459e3e76967564aca0b6a14ded))


### Bug Fixes

* **api:** regenerate the clients for the secrets contract ([ea29e11](https://github.com/firetower-cloud/firetower/commit/ea29e1100e6c1596e5c711213c3a52c2b5144efc))
* **api:** regenerate the contract and all three clients ([4f38836](https://github.com/firetower-cloud/firetower/commit/4f388361d70b39af82ac42dfbdfbdb5178ae8dc9))
* **codex:** install code-mode host sidecar with CLI binary ([357751c](https://github.com/firetower-cloud/firetower/commit/357751c73b5d4b68ad0f71cfc447490d1050d455))
* **codex:** install code-mode host sidecar with CLI binary ([0a58d89](https://github.com/firetower-cloud/firetower/commit/0a58d89a3d3ed2d489a211f1d08736d731da867a))
* request workflow scope for new GitHub connections ([b64ac10](https://github.com/firetower-cloud/firetower/commit/b64ac101e47fdbb7fe102ec9f15523a02d7060eb))
* request workflow scope for new GitHub connections ([6230400](https://github.com/firetower-cloud/firetower/commit/6230400bf1be7896b4b3739448e5ae308475b84b))
* **secrets:** allow adding new secrets from the UI ([7573831](https://github.com/firetower-cloud/firetower/commit/75738318581f4e1ef919cd17101385d50d50c822))
* **secrets:** allow adding new secrets from the UI ([5d0a472](https://github.com/firetower-cloud/firetower/commit/5d0a4729e24f56ab62a6ebf1e6625b1a1ec310a2))
* show GitHub errors and allow changing client ID ([198e214](https://github.com/firetower-cloud/firetower/commit/198e214dedf62a2a87db209f1865128225d18ba8))

## [0.41.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.41.0...firetower-v0.41.1) (2026-09-25)


### Bug Fixes

* **kimi:** install the published binary, and read the login off stderr ([103af07](https://github.com/firetower-cloud/firetower/commit/103af07d55ee58a355c85e59bcdb86265d536ed7))
* **kimi:** let the reason a sign-in failed reach the person ([696430e](https://github.com/firetower-cloud/firetower/commit/696430ebaef040a9ede85b6a4f33a4c04f81b9fa))
* **kimi:** use published binary instead of npm, fix login stderr ([d264fdd](https://github.com/firetower-cloud/firetower/commit/d264fddac10e6cb53fc8cb6aa0dfd86b5de1883a))

## [0.41.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.40.2...firetower-v0.41.0) (2026-09-25)


### Features

* add an experimental ACP transport with Kimi Code ([#101](https://github.com/firetower-cloud/firetower/issues/101)) ([5d84e48](https://github.com/firetower-cloud/firetower/commit/5d84e48a35bf410958d04004c4c5428bd4a38fc0))
* add mobile app QR codes to Get the app page ([6388a3f](https://github.com/firetower-cloud/firetower/commit/6388a3fbea9b54cb2f5b8a7196cb3cefcc0812a9))
* **conversation:** show the pictures an agent hands back ([27431b9](https://github.com/firetower-cloud/firetower/commit/27431b94757fa1644c35dbf7641e14908ffb4bde))
* **kimi:** connect an account from the control plane, and install it ([fde88f0](https://github.com/firetower-cloud/firetower/commit/fde88f04ad7eb1f6bdc7acea8fb6f7435aaa7a75))
* reuse model and effort controls for Kimi ACP ([e2d1c7c](https://github.com/firetower-cloud/firetower/commit/e2d1c7c06c48ed2f359ba6a27a5a7496b8c05d13))
* **server:** reclaim what a finished workspace was holding ([ee4a961](https://github.com/firetower-cloud/firetower/commit/ee4a961925727a7351bbbea4bd3b7c207c155e16))
* show agent screenshots and reclaim finished workspaces ([b5a766b](https://github.com/firetower-cloud/firetower/commit/b5a766b3755cfb6d1fc59e7ae5868cdc88823220))
* **web:** hand out the phone app with a code to scan ([3c385e8](https://github.com/firetower-cloud/firetower/commit/3c385e85c1b2977a38fb850e31d4693651dc06ad))


### Bug Fixes

* keep pending echoes from skipping the next ACP turn ([9032565](https://github.com/firetower-cloud/firetower/commit/90325651d80e81617d385bade11b094ec4189cfa))
* preserve ACP tool snapshots and exact approval semantics ([da54972](https://github.com/firetower-cloud/firetower/commit/da5497266d5b034db1a6134ccc9f935e894d85f1))

## [0.40.2](https://github.com/firetower-cloud/firetower/compare/firetower-v0.40.1...firetower-v0.40.2) (2026-09-24)


### Bug Fixes

* **mobile:** submit to TestFlight with the EAS API key and a literal ascAppId ([e8f071a](https://github.com/firetower-cloud/firetower/commit/e8f071a20bdca040d627ae41d1810b1ced8a61d3))

## [0.40.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.40.0...firetower-v0.40.1) (2026-09-23)


### Bug Fixes

* **mobile:** keep build numbers on EAS and read the version from package.json ([df4cfb9](https://github.com/firetower-cloud/firetower/commit/df4cfb961fcce8d0afd73626b69fa35f1621c075))

## [0.40.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.39.0...firetower-v0.40.0) (2026-09-23)


### Features

* **mobile:** a React Native client, against a real control plane ([c0e8fe7](https://github.com/firetower-cloud/firetower/commit/c0e8fe72a7300d52fcc9c5a0edf008d85b9f4733))
* **mobile:** the type scale reaches the screens made of text ([533bcd4](https://github.com/firetower-cloud/firetower/commit/533bcd441a14961a980352d8556d8d52c036db0e))
* paginate conversation on initial load and backward scroll ([9aae01f](https://github.com/firetower-cloud/firetower/commit/9aae01f3b7afad8e01a3659af54f333835d36ab9))
* paginate conversation on initial load and backward scroll ([8cc599a](https://github.com/firetower-cloud/firetower/commit/8cc599aa8b35f4eddb82134ff92c315e5a86dd25))
* paginate conversation on initial load and backward scroll ([5fc9785](https://github.com/firetower-cloud/firetower/commit/5fc97857cb155d5ca40e54c4d880376a989dfc1a))

## [0.39.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.38.1...firetower-v0.39.0) (2026-09-21)


### Features

* add voice dictation to composer ([7b86f89](https://github.com/firetower-cloud/firetower/commit/7b86f896b69d482dbfb823a6a21385713055c487))
* implement voice dictation with OpenAI Realtime ([ca0b304](https://github.com/firetower-cloud/firetower/commit/ca0b30421a371f86b56b980e5b6031ccdadd1818))
* implement voice dictation with OpenAI Realtime ([016ad0b](https://github.com/firetower-cloud/firetower/commit/016ad0b3e4ca681cbd6f7b1fad64637491ceda9f))
* **voice:** add dictation support with OpenAI realtime ([8a2c836](https://github.com/firetower-cloud/firetower/commit/8a2c83663ad08f2c6294ef29bcf2b08ac1ec71e8))

## [0.38.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.38.0...firetower-v0.38.1) (2026-09-20)


### Bug Fixes

* **updates:** survive restarts and upgrade workers reliably ([b2b036c](https://github.com/firetower-cloud/firetower/commit/b2b036cb9dd80607f316d47b73a72a8a3ab018c1))
* **updates:** survive restarts and upgrade workers reliably ([e07df78](https://github.com/firetower-cloud/firetower/commit/e07df78b95d89e84828a10e10a8e5dc1b92e7627))

## [0.38.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.37.0...firetower-v0.38.0) (2026-09-18)


### Features

* add image tabs and workspace image support ([680b4ad](https://github.com/firetower-cloud/firetower/commit/680b4adbd6a17572f982615d89d65d086a1b4ea8))
* add image tabs and workspace image support ([70844d7](https://github.com/firetower-cloud/firetower/commit/70844d73104a95ea7797fa3e0018bd9e5ee1abb6))


### Bug Fixes

* ensure annotation card stays on screen for large selections ([ebc8143](https://github.com/firetower-cloud/firetower/commit/ebc814304082afb12a56c4975f0c0cb97d8c0380))
* ensure annotation card stays on screen for large selections ([4788e29](https://github.com/firetower-cloud/firetower/commit/4788e29ebfc47fda32b23c49ddc534a1776a704f))
* **ft-core:** parse binary file paths from diff headers correctly ([61d04d1](https://github.com/firetower-cloud/firetower/commit/61d04d186534ac8e4f1a1451d462919cf2d9b1c8))
* **ft-core:** parse binary file paths from diff headers correctly ([bce11dc](https://github.com/firetower-cloud/firetower/commit/bce11dcab065b527351ac24a73cfb082c3c4003c))

## [0.37.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.36.2...firetower-v0.37.0) (2026-09-18)


### Features

* broadcast status changes as events for instant UI sync ([1688319](https://github.com/firetower-cloud/firetower/commit/1688319c66ced5c5ee1d072f4ee986e5adfa8fa1))
* broadcast status changes as events for instant UI sync ([48bd48d](https://github.com/firetower-cloud/firetower/commit/48bd48d05a7a3ea607da3b36d3fbfe1f4b112dae))
* drag-and-drop file uploads with progress and limits ([aa4be7e](https://github.com/firetower-cloud/firetower/commit/aa4be7e6d29cdacd10703e1be7eb16f9454422da))
* drag-and-drop file uploads with progress and limits ([8e06607](https://github.com/firetower-cloud/firetower/commit/8e06607675e6242d2e6476ca91fc0b662151a6a7))
* let worker-only upgrades proceed without updater token ([a8701bc](https://github.com/firetower-cloud/firetower/commit/a8701bc9c944aadc69c933f7a5b6b03f83024c81))
* let worker-only upgrades proceed without updater token ([8192123](https://github.com/firetower-cloud/firetower/commit/81921231fb47522f48bdb93a6e4508e66121110d))

## [0.36.2](https://github.com/firetower-cloud/firetower/compare/firetower-v0.36.1...firetower-v0.36.2) (2026-09-17)


### Bug Fixes

* a conversation is read once and kept, not re-streamed on every open ([037ff05](https://github.com/firetower-cloud/firetower/commit/037ff05d0eaf5d0f0a1d5626c309c3f32d4a3766))
* **conversation:** cache session transcripts to eliminate replay on ([70013bf](https://github.com/firetower-cloud/firetower/commit/70013bf27607940fe5aa99e8270d8f895714e3ce))

## [0.36.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.36.0...firetower-v0.36.1) (2026-09-16)


### Bug Fixes

* **server:** toggling an agent keeps its credential, and no account is invented ([7535567](https://github.com/firetower-cloud/firetower/commit/753556752f1cfa993a2012c9973f59b70426e578))

## [0.36.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.35.0...firetower-v0.36.0) (2026-09-16)


### Features

* **install:** the control plane installs with one line, and the image builds again ([8ed813e](https://github.com/firetower-cloud/firetower/commit/8ed813ed495cf046ab8ef5282bedac97bf0b8740))
* **install:** the control plane installs with one line, and the image builds again ([75b0c10](https://github.com/firetower-cloud/firetower/commit/75b0c10be1306055bbd38fd4e7a53976232beb18))

## [0.35.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.34.3...firetower-v0.35.0) (2026-09-16)


### ⚠ BREAKING CHANGES

* **worker:** the worker runs on the machine itself

### Features

* **hosts:** adding a machine carries on to installing the worker ([aada912](https://github.com/firetower-cloud/firetower/commit/aada91244cb00b81ed54b46f07bc076d14000024))
* **hosts:** the agents are on the machine's panel and in the dialogs ([d4e9448](https://github.com/firetower-cloud/firetower/commit/d4e9448c26ffeaba459933ef8fd2e8cdcb5613b4))
* **hosts:** the key is what a person gives a machine; the panel does the rest ([51d5a82](https://github.com/firetower-cloud/firetower/commit/51d5a824d69a6ab766900dc918a206dd906039d4))
* **worker:** the worker runs on the machine itself ([4ffe8e7](https://github.com/firetower-cloud/firetower/commit/4ffe8e7195b3bdc959576e7eee20b7d460dbc359))


### Bug Fixes

* **hosts:** the by-hand authorized_keys lines use ~ rather than guessing the home directory ([07ebe83](https://github.com/firetower-cloud/firetower/commit/07ebe830842c5986ea7d772fe5fe6e53cbf33db6))

## [0.34.3](https://github.com/firetower-cloud/firetower/compare/firetower-v0.34.2...firetower-v0.34.3) (2026-09-15)


### Bug Fixes

* **server:** the update check picks its own package's newest release ([4c8b1ac](https://github.com/firetower-cloud/firetower/commit/4c8b1acc8afc8330d1d237b1d9d42d27bfbf500b))

## [0.34.2](https://github.com/firetower-cloud/firetower/compare/firetower-v0.34.1...firetower-v0.34.2) (2026-09-15)


### Bug Fixes

* **agents:** stopping a turn asks the agent rather than signalling it ([b7e221c](https://github.com/firetower-cloud/firetower/commit/b7e221c20c995b047c035046664d9f6a5d616199))

## [0.34.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.34.0...firetower-v0.34.1) (2026-09-14)


### Bug Fixes

* **server:** the API answers the desktop app's origin in production ([973cc27](https://github.com/firetower-cloud/firetower/commit/973cc276b092ccb068188b9c90bb067efe6ff498))

## [0.34.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.33.0...firetower-v0.34.0) (2026-09-14)


### Features

* **desktop:** the disk image is an installer again ([917ed47](https://github.com/firetower-cloud/firetower/commit/917ed4751e034e44da5a7dcd7d72163e4a3fa9ee))

## [0.33.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.32.2...firetower-v0.33.0) (2026-09-14)


### Features

* connect the Mac client to a real control plane ([4c4643d](https://github.com/firetower-cloud/firetower/commit/4c4643d649abff6dc5d2578da6fd1ae8004f1b87))
* **desktop:** add an agent to the workspace, and hand it notes ([4e1b2ec](https://github.com/firetower-cloud/firetower/commit/4e1b2ecc307b3790866e7d23e55fcf08f0ab4b4c))
* **desktop:** links leave the app, the tree marks what is not committed ([6030ad1](https://github.com/firetower-cloud/firetower/commit/6030ad198c87fca935b29a5f508b00828421f5b9))
* **desktop:** preview a session's port, and annotate it ([a8eeac7](https://github.com/firetower-cloud/firetower/commit/a8eeac776141523a9fdfe6f5f72432ae82318799))
* **desktop:** the preview's address follows the page ([1e8974b](https://github.com/firetower-cloud/firetower/commit/1e8974b7b0d7845bfcae469f0cbc57ca67dac627))
* **desktop:** Windows, the keychain, installers ([10cc003](https://github.com/firetower-cloud/firetower/commit/10cc00344f5adf0710133e1caadf3fd8480ff0be))
* the web app is the admin console ([45ba96a](https://github.com/firetower-cloud/firetower/commit/45ba96a9b248bf377e0f115787ea825153372115))


### Bug Fixes

* **desktop:** compile the plugins on every platform ([824c148](https://github.com/firetower-cloud/firetower/commit/824c148874b299f51d5cb31996f003acd63bf5fb))
* **server:** the checks the backend workflow runs ([52fb444](https://github.com/firetower-cloud/firetower/commit/52fb4443505ccd29efc5396332b3185918c5b84d))
* **server:** the dying-child test waits for the reader ([f1c06b6](https://github.com/firetower-cloud/firetower/commit/f1c06b64ed6575f0e90a713c1dd66c6bc0ad9aae))
* **web:** setting up navigates after render, and can be previewed while developing ([c0649f0](https://github.com/firetower-cloud/firetower/commit/c0649f09ff575b27f5c65d2d79dc294ee91e45e2))
* **web:** the console's cards have room inside, and their notes read as notes ([6ad6b82](https://github.com/firetower-cloud/firetower/commit/6ad6b82d3182795059d13c53d541c2880b85ea82))
* **worker:** the probe agreement test asks a fake agent ([266c507](https://github.com/firetower-cloud/firetower/commit/266c5077ef301dc36892f9bf5cfbc0d11e61ea41))

## [0.32.2](https://github.com/firetower-cloud/firetower/compare/firetower-v0.32.1...firetower-v0.32.2) (2026-09-12)


### Bug Fixes

* **updates:** upgrade from the control plane again ([195242a](https://github.com/firetower-cloud/firetower/commit/195242a65a50f19256bcbdf05beb0cc6e729e38c))
* **updates:** upgrade from the control plane again ([d04af2c](https://github.com/firetower-cloud/firetower/commit/d04af2cad7d1f401ffcba88de1582b0594e4029b))

## [0.32.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.32.0...firetower-v0.32.1) (2026-09-11)


### Bug Fixes

* **host-execution:** reach workers again ([79886a6](https://github.com/firetower-cloud/firetower/commit/79886a64e7cb1b6a9926f536f665ed715ef46381))
* **host-execution:** reach workers again ([62997c3](https://github.com/firetower-cloud/firetower/commit/62997c3ed247b125fd3fec1f9573585c24e1e950))

## [0.32.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.31.0...firetower-v0.32.0) (2026-09-11)


### Features

* **host-execution:** simplify machine setup and auto-install worker ([5d09949](https://github.com/firetower-cloud/firetower/commit/5d09949d063794d0a408a0987e5c390ce7a55c6f))
* **host-execution:** simplify machine setup and auto-install worker ([03aff30](https://github.com/firetower-cloud/firetower/commit/03aff308d7f1d5dc25944b5c9143f5c00f6f1fad))

## [0.31.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.30.1...firetower-v0.31.0) (2026-09-11)


### Features

* Add explicit container and host execution for local and remote workers ([6c3c1f0](https://github.com/firetower-cloud/firetower/commit/6c3c1f09699051081f90844480686520863d2a66))
* Add explicit container and host execution for local and remote workers ([241e44c](https://github.com/firetower-cloud/firetower/commit/241e44ce987dfa56c1d31ada205a45043325343a))
* add support for Linear in task management ([2623362](https://github.com/firetower-cloud/firetower/commit/2623362a73e9c53c1d2f777b7c79e333badd98fc))
* add support for Linear in task management ([ba326d0](https://github.com/firetower-cloud/firetower/commit/ba326d0f81c7295ebc60ba4a95794fd9b9cf59ec))
* manage updates directly from the control plane ([ba1b880](https://github.com/firetower-cloud/firetower/commit/ba1b880bc185f3f50df35acf28f68593c2e3fcd2))
* manage updates directly from the control plane ([50ff17c](https://github.com/firetower-cloud/firetower/commit/50ff17c90a7297a0584e84cd25bc05216654c52d))


### Bug Fixes

* keep a message that has been sent but not yet echoed ([06dc5ca](https://github.com/firetower-cloud/firetower/commit/06dc5cae48cdff0bf7916b6e0b4087acd5f110ba))

## [0.30.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.30.0...firetower-v0.30.1) (2026-09-11)


### Bug Fixes

* [#81](https://github.com/firetower-cloud/firetower/issues/81) ([1cab04f](https://github.com/firetower-cloud/firetower/commit/1cab04f34b48475b294e9d03e80c43de828dbdab))
* apply permission mode change to running session ([1cd421d](https://github.com/firetower-cloud/firetower/commit/1cd421dd8744d8d92ea07b2976ddc1defd0d058a))
* change the permission mode of the session that is running ([552ab29](https://github.com/firetower-cloud/firetower/commit/552ab292c1f5ba90feb7a7ca9ca6545fe00bc22a))
* enable Codex PR generation in workspaces ([919dc35](https://github.com/firetower-cloud/firetower/commit/919dc35877b69f9da0107b3af4c2dd1588736e33))
* enable Codex PR generation in workspaces ([ff0853a](https://github.com/firetower-cloud/firetower/commit/ff0853ac92ad819127f97fc5b8014c0b6de58928))
* keep a Codex session's settings when its agent is restarted ([bc2e2c1](https://github.com/firetower-cloud/firetower/commit/bc2e2c19670b816f3de6e9989af8c4241c6157d7))

## [0.30.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.29.0...firetower-v0.30.0) (2026-09-10)


### Features

* multiple accounts per provider ([3d0780d](https://github.com/firetower-cloud/firetower/commit/3d0780d57c50138942ba86d5718c700c405a9bd4))
* multiple accounts per provider ([44ad3c1](https://github.com/firetower-cloud/firetower/commit/44ad3c17249609b8fa96bd0cef04361c885ca76b))
* support multiple accounts per AI provider with quota detection and in-chat switching ([a2a03b0](https://github.com/firetower-cloud/firetower/commit/a2a03b0d33138306dca79ecfc95b4f35de7f8294))
* support multiple accounts per AI provider with quota detection and in-chat switching ([8c08259](https://github.com/firetower-cloud/firetower/commit/8c082598d2b9fa0c0440916a3caa3527d4f9ce64))


### Bug Fixes

* claude token counter ([af5fd89](https://github.com/firetower-cloud/firetower/commit/af5fd898253f7f0afc8ce552b9b9358138a4ec58))

## [0.29.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.28.2...firetower-v0.29.0) (2026-09-10)


### Features

* annotate application previews and send feedback to agents ([1e56ce4](https://github.com/firetower-cloud/firetower/commit/1e56ce4a441f2b76889ca5dab493fdada524c604))
* annotate application previews and send feedback to agents ([ab2fc2a](https://github.com/firetower-cloud/firetower/commit/ab2fc2aa7cf2d1d4935950c3dde267b86178d299))


### Bug Fixes

* take down an approval once it has been answered ([46802f0](https://github.com/firetower-cloud/firetower/commit/46802f0ecd4fa936a34e8f104b16b0c94c6dc51a))

## [0.28.2](https://github.com/firetower-cloud/firetower/compare/firetower-v0.28.1...firetower-v0.28.2) (2026-09-10)


### Bug Fixes

* let a session whose agent has gone be started again ([32c4210](https://github.com/firetower-cloud/firetower/commit/32c42101717bf10acf303f2e230b3ece4bee1056))
* say why a turn failed ([731f21f](https://github.com/firetower-cloud/firetower/commit/731f21f3c14de04e3686755da6f68ed89120ba81))

## [0.28.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.28.0...firetower-v0.28.1) (2026-09-10)


### Bug Fixes

* draw a modal over the window, not inside the rail ([3bc2aba](https://github.com/firetower-cloud/firetower/commit/3bc2aba311f0402c1cebec94522f1fbd95b17292))

## [0.28.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.27.1...firetower-v0.28.0) (2026-09-10)


### Features

* mobile support ([ca0347f](https://github.com/firetower-cloud/firetower/commit/ca0347fc56cb3ef81fe2e167d67555528872733e))


### Bug Fixes

* let a sheet stay open on a phone ([6c715e5](https://github.com/firetower-cloud/firetower/commit/6c715e5a8921ff83b61c058df858afb477a32c14))

## [0.27.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.27.0...firetower-v0.27.1) (2026-09-10)


### Bug Fixes

* compare a session against the base as it is now ([f8be170](https://github.com/firetower-cloud/firetower/commit/f8be17014b630c42dbf1d8c81e1bd276dd700f4d))
* keep the worker answering while a session streams ([cee6646](https://github.com/firetower-cloud/firetower/commit/cee66465031073c880a7171b77e5043a62fbbe86))

## [0.27.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.26.1...firetower-v0.27.0) (2026-09-08)


### Features

* automatic certificates for a private name, via DNS-01 ([1a13602](https://github.com/firetower-cloud/firetower/commit/1a13602df3ff3502215cc90deec3f41835df2e51))
* obtain and renew the certificate over DNS-01 ([bfab182](https://github.com/firetower-cloud/firetower/commit/bfab18250fc0bd2abb7bd5509d693b0e57d9fb21))

## [0.26.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.26.0...firetower-v0.26.1) (2026-09-07)


### Bug Fixes

* store the workspace share in the spelling serde reads ([2e7070c](https://github.com/firetower-cloud/firetower/commit/2e7070cdda17421d5c0ea36ec717abc0342dae66))

## [0.26.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.25.0...firetower-v0.26.0) (2026-09-07)


### Features

* enforce workspace resource limits with live controls ([c24113c](https://github.com/firetower-cloud/firetower/commit/c24113cabcc6048562d7f852b5f488a87d6d6920))
* enforce workspace resource limits with live controls ([5023d83](https://github.com/firetower-cloud/firetower/commit/5023d832b3995720a3e337e8e3f9a5412450c3fd))

## [0.25.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.24.0...firetower-v0.25.0) (2026-09-07)


### Features

* give worker sessions a working docker ([010231c](https://github.com/firetower-cloud/firetower/commit/010231c06578274eda1b2b7cb63a1a48ef672766))
* give worker sessions a working docker ([83543cb](https://github.com/firetower-cloud/firetower/commit/83543cbd7da00e3828a15ebc60a26d3f3b40ceae))

## [0.24.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.23.0...firetower-v0.24.0) (2026-09-07)


### Features

* **chat:** make the multi-choice component collapsible ([54d16db](https://github.com/firetower-cloud/firetower/commit/54d16dbb4c239b9f9dc59691bfafc450d877de74))
* **chat:** make the multi-choice component collapsible ([a2f2edb](https://github.com/firetower-cloud/firetower/commit/a2f2edbb6bc3a0b310a08a680b72af42f7baf129))
* give worker sessions a working Docker ([66da7b2](https://github.com/firetower-cloud/firetower/commit/66da7b2b91f6716ad6e7b79471e9e4d3fa96f1b1))
* give worker sessions a working Docker ([4710498](https://github.com/firetower-cloud/firetower/commit/47104989fc41d4a0fb771bb6e6e2c35869c546b6))

## [0.23.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.22.0...firetower-v0.23.0) (2026-09-06)


### Features

* keep the control plane on loopback, and TLS behind a profile ([2564216](https://github.com/firetower-cloud/firetower/commit/2564216229b4b129cd0a60ffa9d433c6926a2a83))
* keep the control plane on loopback, and TLS behind a profile ([7f0b967](https://github.com/firetower-cloud/firetower/commit/7f0b9672a0ea39d1d169b5a2b75f747545c6ceb2))

## [0.22.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.21.0...firetower-v0.22.0) (2026-09-06)


### Features

* **chat:** add copy to clipboard feature for command and files ([64eaa35](https://github.com/firetower-cloud/firetower/commit/64eaa3558f1f221329ab9696dc782a5aab7e541e))
* **chat:** add copy to clipboard feature for command and files ([73b41da](https://github.com/firetower-cloud/firetower/commit/73b41da09084a715d2d958d3232e2a3f9e9dd0a5))
* **login:** fix 401 responses causing login screen to be visible ([cdbe1bd](https://github.com/firetower-cloud/firetower/commit/cdbe1bda6886d6dfac1fa32ab864b4801c7091ff))
* **login:** fix 401 responses causing login screen to be visible ([089dbae](https://github.com/firetower-cloud/firetower/commit/089dbaef44da74aa7cbe7e96c0b00875660c6322))


### Bug Fixes

* pass credentials to the agent to generate commit text ([f29ef1e](https://github.com/firetower-cloud/firetower/commit/f29ef1e623eaf9fc2f8a71a4d19b054bbde6c14d))
* pass credentials to the agent to generate commit text ([a221c44](https://github.com/firetower-cloud/firetower/commit/a221c44ca12d88b45881b4acded12e0f17f7264e))

## [0.21.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.20.0...firetower-v0.21.0) (2026-09-01)


### Features

* close a workspace from any view of the panel ([01795eb](https://github.com/firetower-cloud/firetower/commit/01795eb1376e3f9b57973847c09a285cb6e57a63))
* close a workspace from any view of the panel ([d0dd92a](https://github.com/firetower-cloud/firetower/commit/d0dd92a96f456c6c43892f67c9b4b209bcb0f9cf))
* reauthorize GitHub to add organizations and repositories ([5ac7fee](https://github.com/firetower-cloud/firetower/commit/5ac7fee3c328118a26465fd1123ef04d6fa7009d))
* reauthorize GitHub to add organizations and repositories ([a65ff24](https://github.com/firetower-cloud/firetower/commit/a65ff243abcb2ffac7c36f0f59447d8e1789ec38))
* write the pull request in a sheet, and link the issue ([0ea4f1a](https://github.com/firetower-cloud/firetower/commit/0ea4f1ae4a32010b4d8ccf55efd63537a39914d9))
* write the pull request in a sheet, and link the issue ([6bd6268](https://github.com/firetower-cloud/firetower/commit/6bd626824d38d1ca1f6786098fbcaccfc65906c8))


### Bug Fixes

* ⌘P opens the file search from anywhere in a session ([bdaa5de](https://github.com/firetower-cloud/firetower/commit/bdaa5de4c9f4ae375a601913a45c1684590a79e4))
* ⌘P opens the file search from anywhere in a session ([f10d24d](https://github.com/firetower-cloud/firetower/commit/f10d24da8cc884e6b6c9cb53580265516f307075))

## [0.20.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.19.0...firetower-v0.20.0) (2026-08-31)


### Features

* reach a session's preview at a hostname of its own ([62f4b58](https://github.com/firetower-cloud/firetower/commit/62f4b587d752b5b6427a56cfb52b68fa21727a70))

## [0.19.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.18.0...firetower-v0.19.0) (2026-08-31)


### Features

* file search and better file tree ([f059c14](https://github.com/firetower-cloud/firetower/commit/f059c145b299faa832d172867259d312d3cc6479))
* preview a session's ports on your own machine ([05bd861](https://github.com/firetower-cloud/firetower/commit/05bd8619ab9aa390ce5f2a7b9998cf57afb8a0eb))

## [0.18.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.17.0...firetower-v0.18.0) (2026-08-30)


### Features

* finish a workspace when its pull request does ([5a9cef4](https://github.com/firetower-cloud/firetower/commit/5a9cef4d3d8d3d2bfa312e482aa2a8ad9f066efa))


### Bug Fixes

* notice a merged pull request in seconds rather than a minute ([747a6d8](https://github.com/firetower-cloud/firetower/commit/747a6d87282fd176bc6fb3658a23f29f42c868c0))

## [0.17.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.16.0...firetower-v0.17.0) (2026-08-30)


### Features

* **worker:** hand the conversation to a restarted agent ([b9fa5b6](https://github.com/firetower-cloud/firetower/commit/b9fa5b61e75469457c8674b002e4eaa67b151fa3))


### Bug Fixes

* **worker:** hand the conversation over instead of leaving it about ([aa7a78e](https://github.com/firetower-cloud/firetower/commit/aa7a78e7faacca901a2c925fa7abcb2f31abbcda))
* **worker:** start a conversation when one cannot be resumed ([7b6620e](https://github.com/firetower-cloud/firetower/commit/7b6620e1b46eab85e6d33576a73be4d3335c9a6d))

## [0.16.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.15.0...firetower-v0.16.0) (2026-08-30)


### Features

* **core:** bring a session's agent back ([fd8d607](https://github.com/firetower-cloud/firetower/commit/fd8d60758c7c6244d77355c241f92ec0c204d742))


### Bug Fixes

* **core:** say when a question has been answered ([b349627](https://github.com/firetower-cloud/firetower/commit/b3496275b703e103cc36324b741e9d3422ed0c1a))

## [0.15.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.14.0...firetower-v0.15.0) (2026-08-30)


### Features

* **web:** drawings render as drawings ([728bd84](https://github.com/firetower-cloud/firetower/commit/728bd84453791e18578337fc14345af7b02f7cd6))


### Bug Fixes

* **server:** push a branch with the owner's token ([592308a](https://github.com/firetower-cloud/firetower/commit/592308a8b2ca8da03cf2504c71cd8850d032c0e7))
* **server:** record session status against the workspace ([0794861](https://github.com/firetower-cloud/firetower/commit/07948610c2c3841e900a19f2d2c7cf6f8d4b4ad5))

## [0.14.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.13.0...firetower-v0.14.0) (2026-08-30)


### Features

* closing an agent's tab ends the agent ([c298374](https://github.com/firetower-cloud/firetower/commit/c2983740e4293bd72489b9e3936f0264ee68e7fb))
* create a workspace, and see what it is called ([c980019](https://github.com/firetower-cloud/firetower/commit/c98001994776e49b5d8f11ff10daceec4d610627))
* home is a page in the rail again, with an overview of everything ([bad6bf1](https://github.com/firetower-cloud/firetower/commit/bad6bf1d0c17e064241f1db2331280ff6fe2f8bb))
* home is a place again, and the workspace screen is only work ([17fafd2](https://github.com/firetower-cloud/firetower/commit/17fafd2fc6a6e40de9e22eb5d1eb4c0e3d2d6342))
* install an agent onto a host from the interface ([7a13941](https://github.com/firetower-cloud/firetower/commit/7a139416a2c825e2dbc04ac054534b528e7192ab))
* one rail everywhere, and setup behind Configuration ([f4931d0](https://github.com/firetower-cloud/firetower/commit/f4931d083013c0fb6f768fe815486eeb3a4b5136))
* pull tasks from GitHub and start a worktree from one ([8e28f30](https://github.com/firetower-cloud/firetower/commit/8e28f30b00e153cb52fa8ab15ef5a9b3b35c94f2))
* redesign the tab system and theme ([ba5d4b3](https://github.com/firetower-cloud/firetower/commit/ba5d4b3f5b1d568a9b4863d645baf436e5d44ba7))
* **server:** one socket for everything that changes on its own ([b5358d7](https://github.com/firetower-cloud/firetower/commit/b5358d7f56bc01531ff0a13d7eaaf7d0f90643a2))
* several agents in one workspace ([7a7217a](https://github.com/firetower-cloud/firetower/commit/7a7217a62d883ec00aafc213cbdc3a68d58690ff))
* the interface on the new system, and a dashboard you can act on ([514dd0c](https://github.com/firetower-cloud/firetower/commit/514dd0c5743966728dc91a03fb91b1bf1353b97c))
* **web:** a workbench, instead of one session per page ([0ec96fb](https://github.com/firetower-cloud/firetower/commit/0ec96fb6515d292dcac0d9e01befd4820dfd4a8d))
* **web:** connect a repository from the new-worktree dialog ([da74565](https://github.com/firetower-cloud/firetower/commit/da745653332800ac73570a75c56522c051602bb9))
* **web:** name the workspace, not the task ([73de7b1](https://github.com/firetower-cloud/firetower/commit/73de7b1119722cc1495a179ce4876b9e070ce8b5))
* **web:** read a task before starting it, and never send it for you ([6d8fea2](https://github.com/firetower-cloud/firetower/commit/6d8fea21340e828fb02c12e09529f95a8cd28c93))
* **web:** show the work, not a summary of it ([68583d0](https://github.com/firetower-cloud/firetower/commit/68583d0f7ace7978fb1d398651fd60cf0bd30cc0))
* **web:** tabs belong to a session, and the header between them goes ([a6851e3](https://github.com/firetower-cloud/firetower/commit/a6851e3b824180b1e858753d71dab1b19e92f58f))
* **web:** the page follows one socket instead of one stream per tab ([1be40d9](https://github.com/firetower-cloud/firetower/commit/1be40d9967f93adfdbece8fd083c7bca4cb09f6e))
* **web:** the rail groups runs under the workspace they are in ([d6a6f57](https://github.com/firetower-cloud/firetower/commit/d6a6f579e75e02a2f14c4f654e5a628e077d25eb))
* **web:** the rail's + cuts a worktree ([4efe344](https://github.com/firetower-cloud/firetower/commit/4efe34430153b3482faa0421a048fc4eee8b57f6))
* **web:** the right panel switches views, and shipping is one of them ([063f926](https://github.com/firetower-cloud/firetower/commit/063f9269c8dd8e98c841dc4ad82386a7ddb0c058))
* **web:** tokens and primitives for one design system ([647270f](https://github.com/firetower-cloud/firetower/commit/647270f06139f6409c8c803657f1872cdb073c53))


### Bug Fixes

* a conversation that stopped had nothing to restart it ([ffc5d96](https://github.com/firetower-cloud/firetower/commit/ffc5d96b5bfe37e99d8b066c4287a69b982e3c1f))
* an agent's transcript is its own, and so is its tab ([d026ee0](https://github.com/firetower-cloud/firetower/commit/d026ee0de8f0be87201d68649cb8cb32b40d7469))
* say when the agent is ready, and stop calling it Working ([143aae8](https://github.com/firetower-cloud/firetower/commit/143aae895e574403fafd443c712cfb2d869ba9b2))
* **server:** Codex opened every session by asking it nothing ([62111a6](https://github.com/firetower-cloud/firetower/commit/62111a6e3397b33d2b477dc410f3d89e6c0d727d))
* **web:** a discarded socket was clearing the reference to its replacement ([56f6674](https://github.com/firetower-cloud/firetower/commit/56f66743239ab5732bfe481d56e875afe83861a5))
* **web:** four pixels inside the terminal, not three ([0f68128](https://github.com/firetower-cloud/firetower/commit/0f681283798a4b834795071e4ac4c4a20b046897))
* **web:** give the composer its edges back, and stop the restore eating a link ([db85dfa](https://github.com/firetower-cloud/firetower/commit/db85dfabbaa34a9eda3b9ec818f82d6c39102910))
* **web:** the agent list vanished from the new-tab menu ([b522a49](https://github.com/firetower-cloud/firetower/commit/b522a498c63d60f5e69629304da08ccef77a1e1f))
* **web:** the new-tab menu said "no agents" while it was still asking ([0037bc4](https://github.com/firetower-cloud/firetower/commit/0037bc44a0bded17ae66e38c94a08e164ba415c5))
* **web:** the terminal is the pane ([b51f833](https://github.com/firetower-cloud/firetower/commit/b51f83390f5c50834020a6962ce7df07ad89e6de))
* **web:** three pixels inside the terminal ([31d2aab](https://github.com/firetower-cloud/firetower/commit/31d2aabd3208154894bd24bf56e8ecc0e80c64ea))
* **worker:** a new agent waited on the log its neighbour left behind ([dc0b409](https://github.com/firetower-cloud/firetower/commit/dc0b409812689c71b69a6d53630346c0f993bea9))
* **worker:** one diff from the merge base, so a file is listed once ([538fedd](https://github.com/firetower-cloud/firetower/commit/538feddd9c82c22a93d97103188f41fb0989c211))


### Performance Improvements

* **web:** stop polling for what the socket already pushes ([0cb8b19](https://github.com/firetower-cloud/firetower/commit/0cb8b1905f495afcf03c112272a9df1195982b28))

## [0.13.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.12.0...firetower-v0.13.0) (2026-08-27)


### Features

* **codex:** confine the agent rather than interrogate it ([cd115bf](https://github.com/firetower-cloud/firetower/commit/cd115bfa5e5df5631eaed22f3587a0fa1b463f5d))
* **codex:** route what it stops for to the card that exists ([8a0e7ef](https://github.com/firetower-cloud/firetower/commit/8a0e7efe3706b4c2c0d87e2897db9b73337bff27))
* **codex:** stop a turn, and survive a restart ([3b25884](https://github.com/firetower-cloud/firetower/commit/3b25884f8858e521e81874734cc7866d2c4437a2))
* **codex:** what a turn cost, and how much of the plan is left ([28bc778](https://github.com/firetower-cloud/firetower/commit/28bc778f2b1d9d23f1fd73ce852069dfb8dfe203))
* connect Codex from the browser ([d5fed03](https://github.com/firetower-cloud/firetower/commit/d5fed030bfa0fbf864eb1a23b82c1bd932de75b3))
* drive Codex ([83633f7](https://github.com/firetower-cloud/firetower/commit/83633f71550a20d223a7773c5f05c154c9757016))
* hand Codex its credential per session ([48ff8c4](https://github.com/firetower-cloud/firetower/commit/48ff8c41e69a32b4634f1c82b8044b7dc44ea834))
* the session controls belong to the agent, not the browser ([5469f6a](https://github.com/firetower-cloud/firetower/commit/5469f6a97b8d9b765f1d68f59f8c9094cf38a498))
* **worker:** sign Codex in with a device code ([dec2666](https://github.com/firetower-cloud/firetower/commit/dec2666fa8894850f51da1eaabef99fbeeea70fb))


### Bug Fixes

* **codex:** open the conversation one message at a time ([37fce05](https://github.com/firetower-cloud/firetower/commit/37fce059a3eed2d77c6d047e5fef6022930798de))
* **codex:** put the words in the bubble ([2b93dcc](https://github.com/firetower-cloud/firetower/commit/2b93dcc444f45cab90506a6acd6420000e371850))
* **codex:** read the thread id from where it actually is ([4a5cba7](https://github.com/firetower-cloud/firetower/commit/4a5cba7db655a9bdc8127cc2dce4285d31794887))
* **codex:** show what the session is actually running ([ad980a4](https://github.com/firetower-cloud/firetower/commit/ad980a493620823baddf6a7256e53f091b228f73))
* **server:** a clean lint ([be1a657](https://github.com/firetower-cloud/firetower/commit/be1a6573c1b760c6ecb1f41dcae52667ecec4bf3))
* stop forwarding every line twice ([65b7ef2](https://github.com/firetower-cloud/firetower/commit/65b7ef2a1be10c7d90114730f0ce9bf4d1ddc66d))
* **web:** let Codex be connected before it can be driven ([1cded9f](https://github.com/firetower-cloud/firetower/commit/1cded9fd8839c303bf1810fb39c1678349b69a20))
* **worker:** a dead watcher was holding the slot ([d597774](https://github.com/firetower-cloud/firetower/commit/d597774b0a7bf94ba925329ab84b1dc420a97d65))
* **worker:** sweep sign-ins nobody finished ([18ea846](https://github.com/firetower-cloud/firetower/commit/18ea8464d85077af709cb99139ba11fe7c6c483b))

## [0.12.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.11.0...firetower-v0.12.0) (2026-08-25)


### ⚠ BREAKING CHANGES

* the worker image no longer contains Claude Code. An existing worker keeps working — the binary is still in its old image until it is recreated — but a worker installed or upgraded from this version has no agent until one is added. `firetower worker install` now asks which to install, and `firetower worker agents add claude-code` does it afterwards.

### Features

* agents are installed onto the volume, not baked into the image ([2e26a5d](https://github.com/firetower-cloud/firetower/commit/2e26a5de98f714a8bdb923383267c41192e930b9))

## [0.11.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.10.0...firetower-v0.11.0) (2026-08-25)


### ⚠ BREAKING CHANGES

* the schema is replaced rather than migrated. There is no upgrade path and none is wanted — nothing has been installed from the old migrations that anybody has to keep. Existing installs start over: `just reset`.

### Features

* one Firetower, several people ([5af538f](https://github.com/firetower-cloud/firetower/commit/5af538f2b7cee67b27c97975dc0dc200009b9ef1))
* **web:** fold a run of tool calls into one row ([7f4ae1f](https://github.com/firetower-cloud/firetower/commit/7f4ae1f83654b18650dd68264de9e548dffe3fd8))
* **web:** say who your commits are authored as, and change it ([910af25](https://github.com/firetower-cloud/firetower/commit/910af2549db2f7dae334ff3e941ed74d56f2bc2f))


### Bug Fixes

* stopping a session no longer leaves it unusable ([5aaf18e](https://github.com/firetower-cloud/firetower/commit/5aaf18e13fc54ba2a9b3e2cb1579e0b92b778d47))
* **web:** a question card taller than the window trapped the session ([cfcad35](https://github.com/firetower-cloud/firetower/commit/cfcad357a18080e2191f19f346e103d432900301))
* **web:** a stray 0 under the composer ([091f7a2](https://github.com/firetower-cloud/firetower/commit/091f7a2d60a8df53f9a967d53ea8eadb5695886c))
* **web:** an invisible reasoning block stopped anything folding ([77b3421](https://github.com/firetower-cloud/firetower/commit/77b3421c45da9fa3fc2c5475b7237803516f433c))
* **web:** the rail told you what was true when the page loaded ([ceeb680](https://github.com/firetower-cloud/firetower/commit/ceeb680288ff60040e4c2f00613cb7ae8517282e))
* **web:** writing a note no longer drags the transcript to the bottom ([041a13f](https://github.com/firetower-cloud/firetower/commit/041a13fcb7a9adbc4930542591ae39bb3d4e3e36))

## [0.10.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.9.1...firetower-v0.10.0) (2026-08-24)


### Features

* **web:** get a session's branch as a worktree on your own machine ([69df760](https://github.com/firetower-cloud/firetower/commit/69df760709d51c4bbb8d0b1dee72d02d68b395e4))


### Bug Fixes

* a commit that committed nothing said it had ([0ee41f9](https://github.com/firetower-cloud/firetower/commit/0ee41f95d54df4adc7e63b81061ee998556b24f7))
* say what the git host actually refused ([765a7b0](https://github.com/firetower-cloud/firetower/commit/765a7b0aea2709a2ccc521a753acbadcd0f7969f))

## [0.9.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.9.0...firetower-v0.9.1) (2026-08-24)


### Bug Fixes

* sessions that collide, and controls that say what they do ([e92a13f](https://github.com/firetower-cloud/firetower/commit/e92a13f49ed710161bf6cb49e5caa0e87858252d))

## [0.9.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.8.0...firetower-v0.9.0) (2026-08-24)


### Features

* let the operator choose the ports Caddy publishes ([c079276](https://github.com/firetower-cloud/firetower/commit/c07927633221c28dcc8261624e9c97ceb8e4e4d8))
* stop offering the shell as an agent ([c68e798](https://github.com/firetower-cloud/firetower/commit/c68e798bd0414058ab892aa97472a60d15921599))
* **web:** a link to the documentation on the rail ([90a85e5](https://github.com/firetower-cloud/firetower/commit/90a85e503b63f8972e14a40d6562694ba9b813d5))
* **web:** say which agents Firetower can actually run ([ab1fea2](https://github.com/firetower-cloud/firetower/commit/ab1fea28f809e916b74fa7c56c231afd26a0c0f8))


### Bug Fixes

* **web:** the launch shortcut goes on the launch button ([44085bc](https://github.com/firetower-cloud/firetower/commit/44085bcda04403af370055e12409f2b1b3581573))

## [0.8.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.7.0...firetower-v0.8.0) (2026-08-23)


### Features

* a session can hold more than one repository ([03f105a](https://github.com/firetower-cloud/firetower/commit/03f105a4a52b608d854401b6e271e7ad0e9fc117))


### Bug Fixes

* add the checkout's pull request in its own migration ([c2308f3](https://github.com/firetower-cloud/firetower/commit/c2308f34edc79bd517677811eba510c03132b2ee))
* **web:** a base branch per repository, and Escape lets you back in ([0946199](https://github.com/firetower-cloud/firetower/commit/0946199a601133c02bb78599cf69f674c6212432))
* **web:** the repository picker opens outside the composer ([46da6f2](https://github.com/firetower-cloud/firetower/commit/46da6f2a5de988d196f4aa57b37f336fd656ce05))

## [0.7.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.6.0...firetower-v0.7.0) (2026-08-23)


### Features

* a session screen you can read, and a meter that means something ([1b3db21](https://github.com/firetower-cloud/firetower/commit/1b3db216df4b0d31c660f28a55a48928b8f12793))
* answer the agent's questions instead of permitting them ([8de5b00](https://github.com/firetower-cloud/firetower/commit/8de5b003dca0923d2ae590c5fbf6e13df490c61c))
* attach any file, not only pictures ([df23b19](https://github.com/firetower-cloud/firetower/commit/df23b190bf6d311c62d53a8c8b12aea440c3f7a5))
* carry a conversation between a browser and a headless agent ([ec4bf6d](https://github.com/firetower-cloud/firetower/commit/ec4bf6d90b31c4b0c3c5228a4126973a25b4fe58))
* **core:** read a coding agent's output as a conversation ([0023e75](https://github.com/firetower-cloud/firetower/commit/0023e75e984ef87797e82e15806619a96f0f1ab6))
* get the work out in one press ([449a40b](https://github.com/firetower-cloud/firetower/commit/449a40b1bc0209386e4490eb062273cc0e30669f))
* let the agent stop and ask, and let somebody answer ([3098935](https://github.com/firetower-cloud/firetower/commit/30989353f30a4d1ecc1ea1ee0493c33f2caa405e))
* paste a picture, mention a file, type a command ([8fcd1fa](https://github.com/firetower-cloud/firetower/commit/8fcd1fa1154d0bc6de7462c7b5c231807f12a086))
* tell somebody when a session stops ([56f7c91](https://github.com/firetower-cloud/firetower/commit/56f7c91862fcfa38bd01f62add2c5bbcda15618c))
* **web:** annotate what the agent said, and send the notes together ([06f65cd](https://github.com/firetower-cloud/firetower/commit/06f65cd64f2484a00b4674f52516e1d93119b78c))
* **web:** answer a question in your own words ([bcca365](https://github.com/firetower-cloud/firetower/commit/bcca3657f7ced2ac2b58f82f80c12cd9065b4ee1))
* **web:** give a session a shape you can read before the words ([aec59c8](https://github.com/firetower-cloud/firetower/commit/aec59c804c3cb69f76091965cf45b365044b6982))
* **web:** give the session the whole window, and the bring-up to the chat ([b8b0a46](https://github.com/firetower-cloud/firetower/commit/b8b0a46d97d96ce77945fae438d4cf564a9c5ab1))
* **web:** keep the answer to a question in the transcript ([5d9cf61](https://github.com/firetower-cloud/firetower/commit/5d9cf61ae8a43878b56db87d059bd857df5c0502))
* **web:** let the agent's text arrive at a readable pace ([0515d61](https://github.com/firetower-cloud/firetower/commit/0515d61c0e1261e53b4fe6e1bcb7235ff7fa2826))
* **web:** make attaching an image something you can see ([baa3319](https://github.com/firetower-cloud/firetower/commit/baa3319534e3e9b45090389a0502ba11bfca55b2))
* **web:** mark only what is running or wrong, and clear the fade ([4f7db5b](https://github.com/firetower-cloud/firetower/commit/4f7db5bd55119f2d61ac8f9d9b6a50585fd80efd))
* **web:** no marker for a session that has handed back ([1108e5a](https://github.com/firetower-cloud/firetower/commit/1108e5a4a8137c2d6dd0a560a7d135b434361c76))
* **web:** rename in place, and stop saying the repo twice ([502fcfb](https://github.com/firetower-cloud/firetower/commit/502fcfb3dcbb4a63e310173f79c031d68c7c2b63))
* **web:** render what the agent wrote as it meant it ([0f84b1b](https://github.com/firetower-cloud/firetower/commit/0f84b1ba7e41adcadffd2ec6b8969fad94dd0359))
* **web:** rework the chat's type, surfaces and composer ([d677647](https://github.com/firetower-cloud/firetower/commit/d6776472403a4e12fcc2815c89811f75874e31d1))
* **web:** show a session as a conversation instead of a screen ([7a7c02b](https://github.com/firetower-cloud/firetower/commit/7a7c02b212ad1fb4419e18bd062fe3676a49c335))
* **web:** show what was handed to a subagent ([8da7f5e](https://github.com/firetower-cloud/firetower/commit/8da7f5e791827df04e4774e1c29517f041723f78))
* **web:** type to annotate, and say that Enter keeps it ([34d00d4](https://github.com/firetower-cloud/firetower/commit/34d00d4b8dfd88e775850d45f29d586efc9aca62))
* **web:** what is behind the context ring ([af60af2](https://github.com/firetower-cloud/firetower/commit/af60af20b01052748e0823b6d37fd63c0d6675b0))
* **worker:** supervise a headless agent and hold its pipes ([bb2b1d5](https://github.com/firetower-cloud/firetower/commit/bb2b1d5e2b23ba351c4edf2b82a818aa79d35f91))


### Bug Fixes

* let one thing decide what a session is doing ([031baeb](https://github.com/firetower-cloud/firetower/commit/031baeb326a2a6740187b447f731946b848a5d98))
* make "Always" mean always ([d19f6aa](https://github.com/firetower-cloud/firetower/commit/d19f6aa0c7aac32e35a67ed99f22fb2a2c00116c))
* order the slash commands by what somebody probably wants ([e1dfeb9](https://github.com/firetower-cloud/firetower/commit/e1dfeb9c03016f5e5ce29ca6441c8cf87fcc19af))
* show the picture that was sent, not just the words with it ([276befe](https://github.com/firetower-cloud/firetower/commit/276befe5b837e7c4f06ea4815637133df04aecbe))
* stop asking about everything, and run the biggest model ([bb10160](https://github.com/firetower-cloud/firetower/commit/bb10160bd5001d4cc755be109f0466965ae3259c))
* the session reader knows about the limit event ([34172ae](https://github.com/firetower-cloud/firetower/commit/34172ae422256f6b912c6b6daf119e4f5d9c34cc))
* two things in one turn cannot share an identifier ([f542ef9](https://github.com/firetower-cloud/firetower/commit/f542ef94ce7f059d003a7ab9c04b17daa3a8f302))

## [0.6.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.5.1...firetower-v0.6.0) (2026-08-22)


### Features

* Claude Code sessions run in auto ([c7e0c75](https://github.com/firetower-cloud/firetower/commit/c7e0c75ba18e63e069241df22f098be7bf4a6469))
* Claude Code starts with edits already approved ([7e98b98](https://github.com/firetower-cloud/firetower/commit/7e98b9812616de9ab8b9d7d3db6621c4c6e4a210))


### Bug Fixes

* the worker's --help describes the worker ([cc6fcea](https://github.com/firetower-cloud/firetower/commit/cc6fceaa20a993eb174098ada347c0f5b328d124))

## [0.5.1](https://github.com/firetower-cloud/firetower/compare/firetower-v0.5.0...firetower-v0.5.1) (2026-08-22)


### Bug Fixes

* `cargo run -p ft-cli` knows which binary it means ([ed07e48](https://github.com/firetower-cloud/firetower/commit/ed07e485ac95bb96a3b95e049c17f4ea6ba66f95))
* the worker answers the callbacks it makes into itself ([cdb67ee](https://github.com/firetower-cloud/firetower/commit/cdb67ee4d5e295de0e3df4e5cfac566952a6ced7))

## [0.5.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.4.0...firetower-v0.5.0) (2026-08-22)


### Features

* Firetower dials out with a key of its own ([6b7a9aa](https://github.com/firetower-cloud/firetower/commit/6b7a9aa992e677be759901ef572809f7e56df97b))
* say what a machine still needs, where you are looking ([4b3c86d](https://github.com/firetower-cloud/firetower/commit/4b3c86d963c580e354672789fb479739e7491863))
* the worker gets a name no person types ([1e8f755](https://github.com/firetower-cloud/firetower/commit/1e8f7558865f0ddff5c50d0491fec9e1087aa365))


### Bug Fixes

* stop the dev stack sharing a namespace with a deployment ([0262117](https://github.com/firetower-cloud/firetower/commit/0262117957c65e0a9aa097a6406fcfbe62948a35))
* try a machine before adding it, and remember its host key ([3b1f614](https://github.com/firetower-cloud/firetower/commit/3b1f614649d99b893c87a0cd2952d0141222b409))

## [0.4.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.3.0...firetower-v0.4.0) (2026-08-19)


### Features

* a shell and the files of a session ([00109df](https://github.com/firetower-cloud/firetower/commit/00109df7e62764405eff18f03c81f9d1772eb0a2))
* force remove a session whose host is gone ([dc433e8](https://github.com/firetower-cloud/firetower/commit/dc433e8dd900154502c26d7c76d40db6b17bd856))
* per-repository environment variables ([3426a31](https://github.com/firetower-cloud/firetower/commit/3426a3143b9de23bcafb7666df78c8948e4345b0))
* sessions get a name ([84ad8ab](https://github.com/firetower-cloud/firetower/commit/84ad8ab803966c72500d49e4da9e06bd2a839ddb))
* the chart labels agents by name ([b7846c5](https://github.com/firetower-cloud/firetower/commit/b7846c5a116e5e67e46d898cb6e0792ffae45084))
* the terminal is focused when you open a session ([8b61a33](https://github.com/firetower-cloud/firetower/commit/8b61a33381d14db749875196ac13a60d042e2a6c))


### Bug Fixes

* the card shows the question the agent is asking ([6e9d5dc](https://github.com/firetower-cloud/firetower/commit/6e9d5dc150b368694c948f8eb0402461fa3ae0e2))

## [0.3.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.2.0...firetower-v0.3.0) (2026-08-19)


### Features

* a worker can dial in, and an image to run the control plane from ([d7c244f](https://github.com/firetower-cloud/firetower/commit/d7c244f4ee68ae0691a320a120dd79cad406745d))
* accounts, and a wizard that finishes setting up ([a066e13](https://github.com/firetower-cloud/firetower/commit/a066e131c26078c8755900054130441c1aeb1db9))
* an unreachable machine stops being fatal ([e8ad612](https://github.com/firetower-cloud/firetower/commit/e8ad6121c5d07cdb0b6d1c59e5e76bedff2e20cd))
* authentication, a bind address, and health checks ([8db94db](https://github.com/firetower-cloud/firetower/commit/8db94dbc32c0a6334f2881b519d8755f5f371ab0))
* one command to run Firetower on a machine you own ([7270188](https://github.com/firetower-cloud/firetower/commit/7270188178b73faa2acb552a7a28a9add6bdbb1a))
* servers are named, not addressed ([ae03386](https://github.com/firetower-cloud/firetower/commit/ae03386408d2cb68e927cd065b150950c4dfef8d))
* the agent says when it stopped ([67a3e2f](https://github.com/firetower-cloud/firetower/commit/67a3e2f4955f39fbd2adb85f3a6e7b5111fb88b8))
* the interface, inside the binary ([288a1c4](https://github.com/firetower-cloud/firetower/commit/288a1c4cca6451f0e2f82ceb4a0e89224d26bf9d))


### Bug Fixes

* a password that must change sends you to the wizard ([2ce8ffd](https://github.com/firetower-cloud/firetower/commit/2ce8ffd5a6b3ce28f3610bbfd6c80433253d081f))
* a session goes back to working, and says what it actually wants ([4a5302e](https://github.com/firetower-cloud/firetower/commit/4a5302ea51a3cbb3407c747a8bb0ad72360d37fa))
* a short initial password no longer stops Firetower starting ([f916a75](https://github.com/firetower-cloud/firetower/commit/f916a7584ebc54463f63ebb86b4adc52557ff663))
* five characters, not twelve ([9670988](https://github.com/firetower-cloud/firetower/commit/9670988df7c67b495be3166f6c02aa3d5dd50b88))
* one unreadable host no longer stops the control plane ([beab775](https://github.com/firetower-cloud/firetower/commit/beab775bf1dc657a3bbaceb4e382ada879a24116))
* opening a session works on the dev server again ([81e0a19](https://github.com/firetower-cloud/firetower/commit/81e0a1938fdefff4ad99f1e39a381b40a785a4d2))
* setting up no longer throws you out of itself ([6de1af8](https://github.com/firetower-cloud/firetower/commit/6de1af81ade4622dd48b2fac5b5c26ad7b7dcdc0))
* the crate creates the folder it embeds ([a4769bc](https://github.com/firetower-cloud/firetower/commit/a4769bc9d2a61b132fc5ee602a5e39d48f756568))
* the interface updates by itself again ([f786aa4](https://github.com/firetower-cloud/firetower/commit/f786aa41268a3b0a0f757ca01dcd631732e0fab9))
* the onboarding tour does what it describes ([b5fd276](https://github.com/firetower-cloud/firetower/commit/b5fd2767059a385553d845e0f3b8147092e399da))
* the tests tidy up after themselves ([c49fa1f](https://github.com/firetower-cloud/firetower/commit/c49fa1f5d7dae3dffec4f1617a25b0af97c39f15))
* the wizard ends with one button, to a real page ([5edad11](https://github.com/firetower-cloud/firetower/commit/5edad11cc156b282f69c7bb5ccf59f48438e99b4))
* **worker:** a long history no longer wedges the worker ([1e505b3](https://github.com/firetower-cloud/firetower/commit/1e505b39d9d3038aeefe6778b0dec7bbceeed30d))


### Reverts

* the worker does not dial in ([e32f701](https://github.com/firetower-cloud/firetower/commit/e32f701a286af58bf2cb3b743402b746285f457f))

## [0.2.0](https://github.com/firetower-cloud/firetower/compare/firetower-v0.1.0...firetower-v0.2.0) (2026-08-16)


### Features

* encrypted secret store, Postgres, and somewhere to run agents ([78a9726](https://github.com/firetower-cloud/firetower/commit/78a972614e5d7a6d7731b72a1ec0f0029587d966))
* reach servers over ssh, and say why when they don't answer ([8a976f4](https://github.com/firetower-cloud/firetower/commit/8a976f476a935e296d986f3249e00efbec8e4a46))
* wip — run and control agent sessions ([1ea0c10](https://github.com/firetower-cloud/firetower/commit/1ea0c1093a56338b441a254f2083b17c48960569))


### Bug Fixes

* **ci:** release from a version marker, not a cargo manifest ([4bbbd23](https://github.com/firetower-cloud/firetower/commit/4bbbd2365351d429917eb4bb8354270986cdc35d))
* keep a session visible while it is being built ([106f3c4](https://github.com/firetower-cloud/firetower/commit/106f3c42c48ea659a4161ffa109546a3a55c9276))
