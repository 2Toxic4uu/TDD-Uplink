# TDD Uplink

A Star Citizen trading companion: plan profitable hauls, record what you actually traded, and know how far to trust every price.

## Trading

**Buy**:
The player purchasing a commodity from a terminal. Always from the player's side.
_Avoid_: purchase, terminal sell

**Sell**:
The player selling a commodity to a terminal. Always from the player's side.
_Avoid_: terminal buy

**Buy Price**:
What the player pays per SCU to Buy a commodity at a terminal.

**Sell Price**:
What the player receives per SCU when they Sell a commodity at a terminal.

**Trade**:
One Buy or one Sell of one commodity at one terminal: a quantity in SCU and a price per SCU.
_Avoid_: transaction, order

**Write-off**:
Cargo that leaves a Ship's hold or a Storage without a Sell (lost to a crash, piracy, a server error, a wipe). Counted as a loss at its Buy cost: the average Buy Price of that commodity in its Run. Never shared with UEX.
_Avoid_: loss entry, dump

**Storage**:
The cargo the player keeps at one Location instead of in a Ship's hold, with what was paid for it. One per Location and Environment. A Buy can go straight into it, and a Sell or Write-off can come out of it. The app keeps it; UEX doesn't know it.
_Avoid_: inventory, stash, warehouse

**Transfer**:
SCU of one commodity moved between a Ship's hold and the Storage at the Ship's Location, in either direction. The cargo keeps its Buy cost. Not a Trade, carries no fee, and is never shared with UEX.
_Avoid_: move, load, unload, store

**Ledger**:
The player's record of their Trades, Write-offs, Runs and Sessions, kept in the app. Its Trades stay in the app unless the player shares them with UEX. The Quantum Ledger tab shows it.
_Avoid_: trade log, history

**Run**:
The Trades and Transfers of one Ship from the first Buy or Transfer into its empty hold until that hold is empty again; may visit several terminals and carry several commodities. A Storage has Runs the same way, which may stay open for a long time while the player waits for a better price. The player can split or merge Runs afterwards.
_Avoid_: trip, haul, loop

**Session**:
A stretch of play made of Trades with no long break between them; a long gap starts a new Session. A Run belongs to the Session of its first Trade or Transfer.
_Avoid_: play time

**Profit**:
For a Run: money from its Sells minus what was paid for everything it Bought, Write-offs included, and minus the fees charged on its Trades (the cargo auto-load fee, on Buy and Sell). Other costs (fuel, repairs, upkeep) are not counted.
_Avoid_: earnings, income, gain

**Expected Profit**:
What a Route should earn: its Planned amount times its Margin. A forecast; what a Run actually made is its Profit.
_Avoid_: profit (for a Route), potential profit

**ROI**:
Expected Profit as a share of what the Planned amount costs to Buy. Says how hard the money works, where Expected Profit says how much it makes.
_Avoid_: return, yield

**Margin**:
Sell Price minus Buy Price per SCU for one commodity between two Terminals.
_Avoid_: spread, markup

**Route**:
A suggested plan to Buy a commodity at one terminal and Sell it at another, with its expected profit. A Run may follow a Route but need not.
_Avoid_: trade route (when the executed haul is meant, that is a Run)

**Planned amount**:
The SCU a Route suggests Buying: the most the Ship can carry, the budget can pay for, the Buy Terminal has in Stock and the Sell Terminal Demands, whichever is smallest. An unknown Stock or Demand doesn't limit it but is pointed out.
_Avoid_: quantity, load

**Ship**:
One vessel the player owns, of a given model, with a cargo capacity in SCU (from the model unless the player overrides it). A Run is flown in one Ship.
_Avoid_: vehicle, model (when the owned vessel is meant)

**Cargo Grid**:
The layout of a Ship's cargo area: its spots and the largest container each spot takes. A Ship's capacity in SCU alone doesn't say whether a given container fits.
_Avoid_: hold layout, cargo map

## World

**Terminal**:
An in-game commodity trading screen where the player Buys and Sells. Prices always belong to a Terminal.
_Avoid_: shop, market, store

**Stock**:
The SCU a Terminal can sell to the player; limits how much they can Buy there. Shown with a level from Out of Stock to Maximum.
_Avoid_: supply, inventory

**Demand**:
The SCU a Terminal will accept from the player; limits how much they can Sell there. Shown with a level from Out of Stock to Maximum.
_Avoid_: capacity, sell stock

**Location**:
Any place in the game world, nested from star system down to station, city or outpost. Every Terminal is at a Location.
_Avoid_: place, spot, POI (unless a UEX point of interest is meant)

**Environment**:
Which game servers the data comes from: LIVE or PTU (the public test server). Data from one Environment never mixes with the other.
_Avoid_: server, branch, channel

**Patch**:
A game version. Prices from an earlier Patch never feed Estimates or make a price Confirmed; the Ledger keeps every Patch.
_Avoid_: version, build, update

## Prices

**Reported Price**:
A Buy or Sell Price from UEX's crowdsourced data, with the time it was reported.
_Avoid_: UEX price, live price

**Observation**:
A Buy or Sell Price the player saw themselves at a terminal, from their own Trade or a Scan, with the time it was seen.
_Avoid_: sighting, own price

**Estimate**:
Our best guess at a Terminal's current price for a commodity: a range, blended from Reported Prices and Observations. A wider range means less certainty.
_Avoid_: prediction, forecast

**Confirmed**:
A price whose newest Reported Price or Observation is younger than the freshness limit. Prices that are not Confirmed are shown as an Estimate.
_Avoid_: verified, fresh

**Scan**:
The prices read from a screenshot of an in-game terminal screen. A Scan is a source of Observations.
_Avoid_: capture, OCR result

**Visit**:
The Scans the player took during one stop at one Terminal, both tabs included; reviewed together. Going to another Terminal or coming back later starts a new Visit.
_Avoid_: group, batch, session

**Submission**:
A Scan the player has reviewed and sent to UEX (**Send**, in Datarunner) as a price report, with its screenshot as evidence. Trades are never sent as Submissions: adding a Trade to the UEX trade log is a **Share**, a different action.
_Avoid_: report, upload

**Share**:
Adds a Trade to the player's UEX trade log (Quantum Ledger). Never a price report: sending a Scan as a Submission is **Send**, a different action.
_Avoid_: send (for Trades), upload
