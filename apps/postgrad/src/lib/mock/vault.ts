import type { NoteKind, NoteSource } from "../types";

/**
 * Sample vault for the mock backend: three rabbit holes (thermodynamics / information theory,
 * the Roman Republic and Empire, molecular biology) with real cross-links between them, and one
 * intentional near-duplicate pair ("Julius Caesar" / "Julius Caesar (Wikipedia)") for the graph
 * chat to merge.
 * Links are not listed by hand — they are derived from the [[wikilinks]] in each body, exactly
 * as the real backend derives them from the Markdown files.
 */

export type SeedNote = {
  id: string;
  title: string;
  kind: NoteKind;
  tags: string[];
  frontmatter?: Record<string, unknown>;
  /** Provenance. The capture id is filled in by the backend, which owns the captures. */
  sources?: NoteSource[];
  body: string;
  cards: [question: string, answer: string][];
};

const concept = (
  slug: string,
  title: string,
  tags: string[],
  body: string,
  cards: [string, string][] = [],
): SeedNote => ({ id: `concepts/${slug}`, title, kind: "concept", tags, body: body.trim(), cards });

const source = (
  slug: string,
  title: string,
  tags: string[],
  frontmatter: Record<string, unknown>,
  body: string,
): SeedNote => ({ id: `sources/${slug}`, title, kind: "source", tags, frontmatter, body: body.trim(), cards: [] });

const PHYS = ["physics", "thermodynamics"];
const INFO = ["information-theory"];
const ROME = ["history", "rome"];
const BIO = ["biology"];

export const seedNotes: SeedNote[] = [
  // ───────────────────────── Thermodynamics & information theory ─────────────────────────
  concept(
    "entropy",
    "Entropy",
    [...PHYS, ...INFO],
    `
# Entropy

Entropy measures how many microscopic arrangements are consistent with what we can observe about a system. A gas spread evenly through a box has high entropy because almost every arrangement of its molecules looks like "gas spread evenly"; the same gas crammed into one corner has low entropy because very few arrangements look like that.

## Three views of the same quantity

| View | Definition | Who |
| --- | --- | --- |
| Thermodynamic | \`dS = δQ_rev / T\` | Clausius, 1865 |
| Statistical | \`S = k_B ln W\` | Boltzmann, Planck |
| Informational | \`H = −Σ p log₂ p\` | Shannon, 1948 |

The thermodynamic definition came first and says nothing about atoms. [[Boltzmann's entropy formula]] explains it by counting [[Microstates and macrostates|microstates]], and [[Shannon entropy]] generalises the count to any probability distribution — which is why the two share a name and a formula.

## Why it only goes up

The [[Second law of thermodynamics]] says the entropy of an isolated system never decreases. This is not a force pushing things towards disorder; it is a statement about counting. High-entropy macrostates correspond to overwhelmingly more microstates, so a system wandering through its microstates is overwhelmingly likely to be found in one.

> "Nothing in life is certain except death, taxes and the second law of thermodynamics." — Seth Lloyd

## Things that follow

- Heat flows from hot to cold, and no engine beats the [[Carnot cycle]].
- Whether a reaction runs is decided by [[Gibbs free energy]], which trades energy against entropy.
- Erasing information has a minimum heat cost ([[Landauer's principle]]), which is what finally exorcised [[Maxwell's demon]].
- The asymmetry between past and future — the [[Arrow of time]] — and the far-future [[Heat death of the universe]].
- Living cells stay ordered by exporting entropy, paid for with [[ATP]].

See also [[Statistical mechanics]] and the [[Ergodic hypothesis]].
`,
    [
      ["In one sentence, what does entropy count?", "The number of microscopic arrangements (microstates) consistent with a system's observable macrostate — more precisely, the logarithm of that number."],
      ["Why does entropy tend to increase, if no force pushes it?", "High-entropy macrostates contain overwhelmingly more microstates, so a system exploring its microstates is overwhelmingly likely to end up in one. It is statistics, not a force."],
      ["Who introduced the thermodynamic definition dS = δQ/T, and when?", "Rudolf Clausius, in 1865 (he also coined the word “entropy”)."],
    ],
  ),
  concept(
    "second-law-of-thermodynamics",
    "Second law of thermodynamics",
    PHYS,
    `
The second law says that the total [[Entropy]] of an isolated system never decreases over time. Two classic equivalent statements:

- **Clausius:** heat does not spontaneously flow from a colder body to a hotter one.
- **Kelvin–Planck:** no cyclic engine can convert heat from a single reservoir entirely into work.

The law is statistical rather than absolute. For a handful of molecules, fluctuations that lower entropy happen all the time; for a mole of gas they are so improbable they will never be seen. This is the content of [[Statistical mechanics]].

It sets the efficiency limit of every heat engine (the [[Carnot cycle]]), it gives time a direction (the [[Arrow of time]]), and taken to its conclusion it predicts the [[Heat death of the universe]]. The most famous attempt to break it is [[Maxwell's demon]].
`,
    [
      ["State the Clausius form of the second law.", "Heat does not spontaneously flow from a colder body to a hotter body."],
      ["Is the second law absolute or statistical?", "Statistical: entropy-lowering fluctuations are possible but become astronomically improbable as the number of particles grows."],
    ],
  ),
  concept(
    "boltzmanns-entropy-formula",
    "Boltzmann's entropy formula",
    PHYS,
    `
$$
S = k_B \\ln W
$$

The entropy $S$ of a macrostate is proportional to the logarithm of $W$, the number of microstates that realise it (see [[Microstates and macrostates]]). The constant $k_B \\approx 1.380649 \\times 10^{-23}\\ \\mathrm{J/K}$ converts a pure count into thermodynamic units.

The logarithm is what makes entropy **additive**: two independent systems have \\(W_1 \\times W_2\\) joint microstates, and \\(\\ln(W_1 W_2) = \\ln W_1 + \\ln W_2\\).

The formula is carved on Boltzmann's tombstone in Vienna, although it was Max Planck who first wrote it in this form. When microstates are not equally likely it generalises to the Gibbs entropy

\\[
S = -k_B \\sum_i p_i \\ln p_i ,
\\]

which is [[Shannon entropy]] up to a constant. It is the bridge between [[Entropy]] as heat and [[Statistical mechanics]].
`,
    [
      ["Write Boltzmann's entropy formula and say what $W$ is.", "$S = k_B \\ln W$, where $W$ is the number of microstates consistent with the macrostate."],
      ["Why is there a logarithm in S = k_B ln W?", "It makes entropy additive: independent systems multiply their microstate counts, and the log turns that product into a sum."],
    ],
  ),
  concept(
    "microstates-and-macrostates",
    "Microstates and macrostates",
    PHYS,
    `
A **microstate** is a complete specification of a system — the position and momentum of every particle. A **macrostate** is what we can actually measure: pressure, volume, temperature, total energy.

Many microstates map to one macrostate. Flip 100 coins: "exactly 50 heads" can happen in about 10²⁹ ways, "100 heads" in exactly one. Nothing forbids 100 heads; it is just one arrangement among 2¹⁰⁰.

The number of microstates behind a macrostate is its *multiplicity* \`W\`, and [[Boltzmann's entropy formula]] turns it into [[Entropy]]. The assumption that an isolated system at equilibrium is equally likely to be in any accessible microstate is the founding postulate of [[Statistical mechanics]].
`,
    [
      ["What is the difference between a microstate and a macrostate?", "A microstate specifies every particle exactly; a macrostate specifies only bulk observables (P, V, T, E). Many microstates correspond to one macrostate."],
    ],
  ),
  concept(
    "statistical-mechanics",
    "Statistical mechanics",
    PHYS,
    `
Statistical mechanics derives the laws of thermodynamics from the statistics of enormous numbers of particles. Temperature becomes average kinetic energy, pressure becomes momentum transfer from collisions, and [[Entropy]] becomes a count of [[Microstates and macrostates|microstates]].

Its central object is the **partition function** \`Z = Σ e^(−Eᵢ / k_B T)\`, from which every equilibrium quantity can be computed. The weight \`e^(−E / k_B T)\` is the Boltzmann factor: states that cost more energy are exponentially less likely.

Developed by Maxwell, Boltzmann and Gibbs in the late 19th century, it explains why the [[Second law of thermodynamics]] holds, and it makes [[Maxwell's demon]] a sharp question rather than a joke. Its formalism was later borrowed wholesale by [[Information theory]].
`,
    [
      ["What is the Boltzmann factor?", "e^(−E / k_B T): the relative probability of a state with energy E at temperature T. Higher-energy states are exponentially less likely."],
      ["Which three physicists founded statistical mechanics?", "James Clerk Maxwell, Ludwig Boltzmann and Josiah Willard Gibbs."],
    ],
  ),
  concept(
    "maxwells-demon",
    "Maxwell's demon",
    [...PHYS, ...INFO],
    `
A thought experiment proposed by James Clerk Maxwell in 1867. A tiny being guards a door between two chambers of gas. It lets fast molecules pass one way and slow ones the other, so one side heats up and the other cools — apparently lowering [[Entropy]] without doing work and violating the [[Second law of thermodynamics]].

## The resolution

1. **Szilard (1929)** reduced the demon to a one-molecule engine and argued that *acquiring* information must cost entropy.
2. **Landauer (1961)** showed the real cost is in *erasing* information, not measuring it.
3. **Bennett (1982)** closed the loop: the demon's memory is finite, so to keep working it must erase old measurements, and by [[Landauer's principle]] that erasure dumps at least as much entropy as the demon removed.

The demon is the reason physicists now treat information as a physical quantity. See [[Information theory]] and [[Shannon entropy]].
`,
    [
      ["What does Maxwell's demon do, and which law does it seem to break?", "It sorts fast and slow gas molecules between two chambers without doing work, creating a temperature difference and apparently lowering entropy — violating the second law."],
      ["What finally resolves the Maxwell's demon paradox?", "The demon must eventually erase its memory of the measurements, and by Landauer's principle erasure generates at least as much entropy as was removed (Bennett, 1982)."],
    ],
  ),
  concept(
    "landauers-principle",
    "Landauer's principle",
    [...PHYS, ...INFO],
    `
Erasing one bit of information dissipates at least

\`\`\`
E = k_B T ln 2
\`\`\`

of heat into the environment. At room temperature this is about 2.9 × 10⁻²¹ J — roughly 0.018 eV.

The point is that *logically irreversible* operations (erase, AND, overwrite) merge two possible states into one. The lost distinction has to go somewhere, and it goes into the [[Entropy]] of the surroundings. Reversible computation, in principle, has no such floor.

Rolf Landauer proposed this at IBM in 1961; it was confirmed experimentally in 2012 with a colloidal particle in a double-well trap. It is the key to [[Maxwell's demon]] and the clearest link between [[Shannon entropy]] and thermodynamic entropy. Modern chips dissipate many orders of magnitude more than the Landauer limit per operation.
`,
    [
      ["What is the minimum energy cost of erasing one bit?", "k_B T ln 2 — about 2.9 × 10⁻²¹ J at room temperature (Landauer's principle)."],
      ["Which kind of computation is subject to the Landauer limit?", "Logically irreversible operations — those that discard information, such as erasure. Reversible computation has no such lower bound in principle."],
    ],
  ),
  concept(
    "shannon-entropy",
    "Shannon entropy",
    INFO,
    `
The average surprise of a random variable:

\`\`\`
H(X) = − Σ p(x) log₂ p(x)     [bits]
\`\`\`

A fair coin has \`H = 1\` bit. A coin that lands heads 90% of the time has \`H ≈ 0.47\` bits: you already mostly know the answer, so each flip tells you less.

Claude Shannon introduced it in 1948 as the foundation of [[Information theory]]. It is the unique measure (up to a constant) that is continuous, maximal for the uniform distribution and additive over independent choices.

## What it buys you

- A hard floor on lossless [[Data compression]]: no code averages fewer than \`H\` bits per symbol.
- Together with noise, the [[Channel capacity]] of a communication link.
- Distances between distributions: [[Kullback–Leibler divergence]] and [[Mutual information]].

The formula is the same as Gibbs's version of [[Boltzmann's entropy formula]]. Von Neumann reportedly told Shannon to call it [[Entropy]] because "no one really knows what entropy is, so in a debate you will always have the advantage".
`,
    [
      ["Write the formula for Shannon entropy.", "H(X) = −Σ p(x) log₂ p(x), measured in bits."],
      ["How much entropy does a fair coin flip have? A 90/10 coin?", "1 bit for the fair coin; about 0.47 bits for the 90/10 coin."],
      ["What does Shannon entropy say about compression?", "It is the lower bound on the average number of bits per symbol for any lossless code (the source coding theorem)."],
    ],
  ),
  concept(
    "information-theory",
    "Information theory",
    INFO,
    `
The mathematical study of quantifying, storing and communicating information, founded almost single-handedly by Claude Shannon's 1948 paper *A Mathematical Theory of Communication*.

Shannon's two big results:

1. **Source coding theorem** — a source can be compressed down to its [[Shannon entropy]] and no further ([[Data compression]]).
2. **Noisy-channel coding theorem** — every channel has a [[Channel capacity]]; below it, error-free communication is possible, above it, impossible.

The radical move was to ignore meaning. A message is a selection from a set of possibilities, and information is the reduction in uncertainty about which was chosen.

The same ideas now run through physics ([[Maxwell's demon]], [[Landauer's principle]]), statistics ([[Kullback–Leibler divergence]], [[Mutual information]]) and biology, where the [[Genetic code]] can be read as an error-tolerant channel code.
`,
    [
      ["Who founded information theory, and with which paper?", "Claude Shannon, with “A Mathematical Theory of Communication” (1948)."],
      ["What are Shannon's two fundamental theorems?", "The source coding theorem (compression is limited by entropy) and the noisy-channel coding theorem (reliable communication is possible up to channel capacity)."],
    ],
  ),
  concept(
    "channel-capacity",
    "Channel capacity",
    INFO,
    `
The highest rate at which information can be sent over a noisy channel with arbitrarily small error. Formally it is the maximum [[Mutual information]] between input and output over all input distributions.

For a band-limited channel with Gaussian noise, the **Shannon–Hartley theorem** gives

\`\`\`
C = B log₂(1 + S/N)     [bits per second]
\`\`\`

where \`B\` is bandwidth and \`S/N\` the signal-to-noise ratio. Doubling bandwidth doubles capacity; doubling power adds only one bit per symbol at high SNR.

Shannon's proof was non-constructive — it showed good codes exist without exhibiting one. Practical codes that approach the limit (turbo codes, LDPC, polar codes) arrived decades later. Part of [[Information theory]].
`,
    [
      ["State the Shannon–Hartley theorem.", "C = B log₂(1 + S/N): capacity in bits per second for bandwidth B and signal-to-noise ratio S/N."],
      ["What happens if you transmit above channel capacity?", "The error probability cannot be made arbitrarily small — reliable communication is impossible above capacity."],
    ],
  ),
  concept(
    "kullback-leibler-divergence",
    "Kullback–Leibler divergence",
    INFO,
    `
A measure of how one probability distribution \`P\` differs from a reference distribution \`Q\`:

\`\`\`
D_KL(P ‖ Q) = Σ p(x) log( p(x) / q(x) )
\`\`\`

Read it as the *extra* bits you pay, on average, for encoding samples from \`P\` with a code optimised for \`Q\`.

- It is always ≥ 0, and zero only when \`P = Q\` (Gibbs' inequality).
- It is **not symmetric** and does not obey the triangle inequality, so it is not a true distance.

It appears everywhere: [[Mutual information]] is a KL divergence, maximum-likelihood fitting minimises one, and the cross-entropy loss in machine learning is [[Shannon entropy]] plus a KL term.
`,
    [
      ["Is KL divergence symmetric?", "No. D_KL(P‖Q) ≠ D_KL(Q‖P) in general, and it does not satisfy the triangle inequality, so it is not a metric."],
      ["What is the coding interpretation of D_KL(P‖Q)?", "The expected number of extra bits needed to encode samples from P using a code that is optimal for Q."],
    ],
  ),
  concept(
    "mutual-information",
    "Mutual information",
    INFO,
    `
How much knowing one variable tells you about another:

\`\`\`
I(X; Y) = H(X) − H(X | Y) = H(X) + H(Y) − H(X, Y)
\`\`\`

It is zero exactly when \`X\` and \`Y\` are independent, and it is symmetric — \`Y\` tells you as much about \`X\` as \`X\` does about \`Y\`. Unlike correlation it captures any kind of dependence, not just linear.

Equivalently, it is the [[Kullback–Leibler divergence]] between the joint distribution and the product of the marginals. Maximised over input distributions it gives the [[Channel capacity]]. Built from [[Shannon entropy]].
`,
    [["When is the mutual information I(X;Y) equal to zero?", "Exactly when X and Y are statistically independent."]],
  ),
  concept(
    "data-compression",
    "Data compression",
    INFO,
    `
Encoding information in fewer bits than the original representation.

- **Lossless** compression (ZIP, PNG, FLAC) reconstructs the input exactly. It works by giving frequent symbols short codes — Huffman coding, arithmetic coding — or by referring back to earlier text, as in Lempel–Ziv. Its limit is the [[Shannon entropy]] of the source.
- **Lossy** compression (JPEG, MP3, H.264) throws away detail people are unlikely to notice, and is governed by rate–distortion theory.

A consequence of the counting argument: no lossless compressor can shrink *every* input. Random data is incompressible, and a file that has already been compressed well looks random.

One of the two pillars of [[Information theory]].
`,
    [
      ["Why can no lossless compressor shrink every possible file?", "Pigeonhole: there are fewer short bit strings than long ones, so some inputs must map to outputs at least as long. Random data is incompressible."],
      ["Name two lossless coding techniques.", "Huffman coding and arithmetic coding (also Lempel–Ziv dictionary methods)."],
    ],
  ),
  concept(
    "gibbs-free-energy",
    "Gibbs free energy",
    [...PHYS, "chemistry"],
    `
\`\`\`
G = H − TS          ΔG = ΔH − TΔS
\`\`\`

At constant temperature and pressure, a process is spontaneous when \`ΔG < 0\`. The equation makes the trade explicit: a reaction can run because it releases heat (\`ΔH < 0\`), because it increases [[Entropy]] (\`ΔS > 0\`), or both — and temperature decides how much the entropy term weighs.

That is why ice melts above 0 °C: melting costs enthalpy but gains entropy, and above the melting point the \`TΔS\` term wins.

\`ΔG\` is also the maximum non-expansion work a process can deliver. Cells exploit this constantly, coupling unfavourable reactions to the strongly negative \`ΔG\` of [[ATP]] hydrolysis; an [[Enzyme]] changes how fast equilibrium is reached, never \`ΔG\` itself. [[Protein folding]] is a delicate balance of the same two terms.
`,
    [
      ["Write the definition of Gibbs free energy and the condition for spontaneity.", "G = H − TS. At constant temperature and pressure a process is spontaneous when ΔG < 0."],
      ["Why does ice melt above 0 °C even though melting absorbs heat?", "The entropy gain of melting, weighted by temperature (TΔS), outweighs the enthalpy cost (ΔH), making ΔG negative."],
    ],
  ),
  concept(
    "carnot-cycle",
    "Carnot cycle",
    PHYS,
    `
An idealised, fully reversible heat engine described by Sadi Carnot in 1824. It runs through four steps — isothermal expansion, adiabatic expansion, isothermal compression, adiabatic compression — between a hot reservoir at \`T_h\` and a cold one at \`T_c\`.

Its efficiency depends only on the two temperatures:

\`\`\`
η = 1 − T_c / T_h
\`\`\`

No engine operating between the same reservoirs can do better; this is one way of stating the [[Second law of thermodynamics]]. Real engines fall short because friction and finite-rate heat flow generate [[Entropy]].

Carnot worked this out before energy conservation was established, reasoning with the (wrong) caloric theory of heat — and still got the right answer.
`,
    [
      ["What is the efficiency of a Carnot engine?", "η = 1 − T_c / T_h, with temperatures in kelvin. It depends only on the reservoir temperatures."],
      ["Who described the Carnot cycle, and when?", "Sadi Carnot, in 1824 (Reflections on the Motive Power of Fire)."],
    ],
  ),
  concept(
    "heat-death-of-the-universe",
    "Heat death of the universe",
    ["physics", "cosmology"],
    `
If the universe keeps expanding and the [[Second law of thermodynamics]] holds, it will eventually reach maximum [[Entropy]]: a uniform, cold, dilute state with no temperature differences left to drive any process. Not a fiery end — a quiet one, in which nothing can happen because there are no gradients to exploit.

The idea goes back to William Thomson (Lord Kelvin) in the 1850s. On current cosmology the timescale is unimaginably long: stars stop forming after roughly 10¹⁴ years, and black holes evaporate over about 10¹⁰⁰ years.

It is the far end of the [[Arrow of time]].
`,
    [["What is the “heat death” of the universe?", "A final state of maximum entropy: uniform temperature, no free-energy gradients, and therefore no processes that can do work."]],
  ),
  concept(
    "arrow-of-time",
    "Arrow of time",
    ["physics", "cosmology"],
    `
The microscopic laws of physics work equally well forwards and backwards, yet eggs break and never unbreak. The **thermodynamic arrow of time** is the direction in which [[Entropy]] increases, as required by the [[Second law of thermodynamics]].

The puzzle is not why entropy rises but why it was ever low. The standard answer is the **past hypothesis**: the universe began in an extraordinarily low-entropy state at the Big Bang, and everything since has been the slide away from it.

Arthur Eddington coined the phrase in 1927. Other arrows — the psychological one (we remember the past), the causal one — are usually argued to follow from the thermodynamic one. Its endpoint is the [[Heat death of the universe]].
`,
    [
      ["What is the “past hypothesis”?", "The assumption that the universe began in a state of very low entropy, which explains why entropy has been increasing ever since."],
      ["Who coined the phrase “arrow of time”?", "Arthur Eddington, in 1927."],
    ],
  ),

  // ─────────────────────────────────────── Rome ───────────────────────────────────────
  concept(
    "roman-republic",
    "Roman Republic",
    ROME,
    `
# Roman Republic

The period of Roman history between the overthrow of the kings (traditionally 509 BC) and the settlement that made [[Augustus]] the first emperor (27 BC). In those five centuries Rome grew from a city-state on the Tiber into the ruler of the Mediterranean.

## How it was governed

- Two **consuls**, elected annually, each able to veto the other.
- The [[Roman Senate]], formally advisory, in practice the centre of policy.
- Popular assemblies that elected magistrates and passed laws.
- **Tribunes of the plebs**, who could veto almost anything on behalf of ordinary citizens.

Polybius admired the result as a mixed constitution: monarchy, aristocracy and democracy holding each other in check.

## How it came apart

Victory in the [[Punic Wars]] brought an empire, vast wealth and a flood of slaves, and the institutions of a city-state could not absorb them. The reform attempts of the [[Gracchi brothers]] ended in political murder. The [[Marian reforms]] tied soldiers to their generals. [[Sulla]] showed that an army could take Rome itself, and [[Julius Caesar]] did it again by [[Crossing the Rubicon]]. What followed was not a restoration but the [[Principate]].

Contemporary witnesses include [[Cicero]] and Sallust.
`,
    [
      ["What are the traditional start and end dates of the Roman Republic?", "509 BC (expulsion of the kings) to 27 BC (the settlement making Octavian “Augustus”)."],
      ["Which Greek historian described the Republic as a mixed constitution?", "Polybius — monarchy (consuls), aristocracy (Senate) and democracy (assemblies) balancing each other."],
      ["What powers did a tribune of the plebs have?", "They could veto acts of magistrates and the Senate and propose laws to the plebeian assembly; their persons were sacrosanct."],
    ],
  ),
  concept(
    "roman-senate",
    "Roman Senate",
    ROME,
    `
The council of former magistrates that steered the [[Roman Republic]]. It had about 300 members for most of the Republic, raised to 600 by [[Sulla]] and briefly to 900 by [[Julius Caesar]].

Strictly, the Senate could only *advise*: its decrees (*senatus consulta*) were not laws. But it controlled public money, foreign policy and the assignment of provinces, and magistrates who held office for one year rarely defied a body they would sit in for life.

Under the [[Principate]] it kept its prestige and lost its independence. [[Augustus]] was careful to treat it with respect, which was the whole trick. The abbreviation **SPQR** — *Senatus Populusque Romanus*, "the Senate and People of Rome" — outlived its power by centuries.
`,
    [
      ["What does SPQR stand for?", "Senatus Populusque Romanus — “the Senate and People of Rome”."],
      ["Were the Senate's decrees legally binding laws during the Republic?", "No. Senatus consulta were formally advice to magistrates; the Senate's power came from control of finance, foreign policy and its members' authority."],
    ],
  ),
  concept(
    "punic-wars",
    "Punic Wars",
    ROME,
    `
Three wars between Rome and Carthage for control of the western Mediterranean.

| War | Dates | Outcome |
| --- | --- | --- |
| First | 264–241 BC | Rome builds a navy and takes Sicily |
| Second | 218–201 BC | [[Hannibal]] invades Italy; Rome wins at Zama |
| Third | 149–146 BC | Carthage is besieged and destroyed |

The second war was the crisis. Hannibal crossed the Alps and annihilated a Roman army at the [[Battle of Cannae]], yet Rome refused to negotiate, avoided pitched battle in Italy, and eventually sent [[Scipio Africanus]] to Africa.

"Punic" comes from *Punicus*, the Latin for Phoenician — Carthage was a Phoenician colony. The wars left the [[Roman Republic]] without a rival and with the wealth and slaves that would destabilise it.
`,
    [
      ["Give the dates of the three Punic Wars.", "264–241 BC, 218–201 BC, and 149–146 BC."],
      ["Why are they called the “Punic” wars?", "From Latin Punicus, “Phoenician”: Carthage was founded as a Phoenician colony."],
    ],
  ),
  concept(
    "hannibal",
    "Hannibal",
    ROME,
    `
Hannibal Barca (247 – c. 183 BC), Carthaginian general and Rome's most dangerous enemy. In 218 BC he marched from Spain across the Pyrenees and the Alps — with war elephants, most of which died — and descended into Italy from the north.

He won three great victories in three years: the Trebia, Lake Trasimene, and the [[Battle of Cannae]]. He then stayed in Italy for fifteen years without ever being able to take Rome; he lacked siege equipment and reinforcements, and Rome's Italian allies mostly held.

Recalled to defend Carthage, he was beaten by [[Scipio Africanus]] at Zama in 202 BC. He later fled east and took poison rather than be handed over to Rome. See [[Punic Wars]].
`,
    [
      ["Which mountain range did Hannibal cross to invade Italy, and in what year?", "The Alps, in 218 BC."],
      ["Why did Hannibal never take Rome despite his victories?", "He lacked siege equipment and reinforcements, and most of Rome's Italian allies stayed loyal."],
    ],
  ),
  concept(
    "battle-of-cannae",
    "Battle of Cannae",
    ROME,
    `
2 August 216 BC, in Apulia. [[Hannibal]], outnumbered, destroyed the largest army Rome had ever fielded — around 80,000 men.

He placed his weakest infantry in a bulging centre and his best troops on the wings. As the Romans pushed the centre back, the line bent into a crescent around them; the African infantry turned inward and the Carthaginian cavalry, having driven off the Roman horse, closed the rear. It is the textbook **double envelopment**.

Ancient sources give 50,000–70,000 Roman dead in an afternoon. Rome's response was to refuse to ransom the prisoners and raise new legions. The battle is still studied by military planners, and it is the low point of the [[Punic Wars]] for Rome.
`,
    [
      ["When was the Battle of Cannae, and who won?", "216 BC. Hannibal's Carthaginian army destroyed a much larger Roman force."],
      ["What tactic is Cannae famous for?", "The double envelopment: a yielding centre drew the Romans in while the wings and cavalry closed around them."],
    ],
  ),
  concept(
    "scipio-africanus",
    "Scipio Africanus",
    ROME,
    `
Publius Cornelius Scipio (236–183 BC), the general who ended the Second Punic War. He survived the [[Battle of Cannae]] as a young officer, took command in Spain in his mid-twenties, and captured New Carthage in 209 BC.

Instead of fighting [[Hannibal]] in Italy he invaded Africa, forcing Carthage to recall its general. At **Zama** in 202 BC he neutralised the war elephants by opening lanes in his line, and his Numidian cavalry decided the battle. The surname *Africanus* was his reward.

His later career was dogged by political prosecutions led by Cato the Elder, and he died in bitter retirement — an early sign of how the [[Roman Republic]] treated men who grew too large. See [[Punic Wars]].
`,
    [["Where and when did Scipio defeat Hannibal?", "At the Battle of Zama, in North Africa, in 202 BC."]],
  ),
  concept(
    "gracchi-brothers",
    "Gracchi brothers",
    ROME,
    `
Tiberius and Gaius Gracchus, tribunes whose reform programmes and violent deaths opened the last century of the [[Roman Republic]].

**Tiberius (tribune 133 BC)** proposed redistributing public land, much of it quietly occupied by the rich, to landless citizens. He bypassed the [[Roman Senate]], had a fellow tribune deposed for vetoing him, and stood for an unprecedented second term. A mob of senators clubbed him to death.

**Gaius (tribune 123–122 BC)** went further: subsidised grain, colonies, courts taken out of senatorial hands. The Senate passed its first "final decree" against him and he died in the fighting in 121 BC.

The lesson everyone drew was that political disputes could be settled by force. Grandsons of [[Scipio Africanus]] through their mother Cornelia.
`,
    [
      ["What was Tiberius Gracchus's central reform?", "Redistributing public land (ager publicus) held beyond the legal limit to landless Roman citizens."],
      ["In which years were Tiberius and Gaius Gracchus killed?", "Tiberius in 133 BC, Gaius in 121 BC."],
    ],
  ),
  concept(
    "marian-reforms",
    "Marian reforms",
    ROME,
    `
Changes to the Roman army traditionally credited to Gaius Marius, consul seven times from 107 BC.

- Recruiting the **capite censi** — citizens with no property — who had been excluded from the legions.
- Standard equipment issued by the state, and the eagle as the single legionary standard.
- Soldiers carrying their own kit: "Marius' mules".

The political consequence mattered more than the military one. Landless soldiers looked to their general, not the state, for pay and a farm on discharge. Armies became personal followings, which [[Sulla]] and then [[Julius Caesar]] turned against Rome itself.

Modern historians doubt there was a single reform package: most changes were gradual, and "Marian reforms" is largely a 19th-century construct. The shift in loyalty is real either way. See [[Roman Republic]].
`,
    [
      ["What change in recruitment is attributed to Marius?", "Enlisting the capite censi — propertyless citizens — into the legions, starting in 107 BC."],
      ["What was the political consequence of the Marian reforms?", "Soldiers depended on their general for pay and land, so armies became loyal to commanders rather than to the Republic."],
    ],
  ),
  concept(
    "sulla",
    "Sulla",
    ROME,
    `
Lucius Cornelius Sulla (138–78 BC), the first Roman to lead an army against Rome. In 88 BC, stripped of a command in favour of Marius, he marched his legions into the city. After fighting Mithridates in the east he returned, won a civil war, and in 82 BC had himself made **dictator** with no time limit.

He posted **proscriptions** — lists of enemies who could be killed on sight and their property confiscated — and thousands died. He then rewrote the constitution to strengthen the [[Roman Senate]] and cripple the tribunes, resigned, and retired to write his memoirs.

His reforms barely outlived him; his example did. A young [[Julius Caesar]] was on the proscription lists and survived. See [[Marian reforms]] and [[Roman Republic]].
`,
    [
      ["What precedent did Sulla set in 88 BC?", "He was the first Roman general to march his army on Rome itself."],
      ["What were Sulla's proscriptions?", "Published lists of declared enemies who could be killed with impunity and whose property was confiscated."],
    ],
  ),
  concept(
    "julius-caesar",
    "Julius Caesar",
    ROME,
    `
Gaius Julius Caesar (100–44 BC): general, politician, author, and the man who ended the [[Roman Republic]] in all but name.

- **60 BC** — forms the informal "First Triumvirate" with Pompey and Crassus.
- **58–50 BC** — conquers Gaul, and writes his own account of it.
- **49 BC** — ordered to give up his army, he chooses [[Crossing the Rubicon]] instead; civil war follows.
- **48 BC** — defeats Pompey at Pharsalus.
- **44 BC** — named *dictator perpetuo*; assassinated on the Ides of March by senators led by Brutus and Cassius.

The conspirators killed the man and had no plan for the system. His will adopted his great-nephew Octavian, the future [[Augustus]]. His calendar reform — the Julian calendar — lasted in the West until 1582. He followed the path [[Sulla]] had opened, with the [[Roman Senate]] unable to stop either.
`,
    [
      ["On what date was Julius Caesar assassinated?", "15 March 44 BC — the Ides of March."],
      ["Whom did Caesar defeat at Pharsalus in 48 BC?", "Pompey the Great."],
      ["What title did Caesar take shortly before his death?", "Dictator perpetuo — dictator in perpetuity."],
    ],
  ),
  // A near-duplicate, as an agent produces when it files a second capture of the same subject
  // under the page's name instead of updating the note it already has.
  concept(
    "julius-caesar-wikipedia",
    "Julius Caesar (Wikipedia)",
    ROME,
    `
Gaius Julius Caesar (12 or 13 July 100 BC – 15 March 44 BC) was a Roman general and statesman. A member of the First Triumvirate, he led the Roman armies in the Gallic Wars before defeating his political rival Pompey in a civil war, and then governed the [[Roman Republic]] as dictator until his assassination.

- His daughter Julia married Pompey; her death in 54 BC loosened the alliance.
- He began the civil war by [[Crossing the Rubicon]] in 49 BC.
- As dictator he enlarged the [[Roman Senate]] to about 900 members and reformed the calendar.
- His adopted heir was Octavian, later [[Augustus]].
`,
    [
      ["On what date was Julius Caesar assassinated?", "15 March 44 BC — the Ides of March."],
      ["Whose marriage tied Caesar to Pompey until 54 BC?", "His daughter Julia, who was married to Pompey and died in 54 BC."],
    ],
  ),
  concept(
    "crossing-the-rubicon",
    "Crossing the Rubicon",
    ROME,
    `
In January 49 BC [[Julius Caesar]] led a single legion across the Rubicon, the small river marking the boundary between his province of Cisalpine Gaul and Italy. A governor who brought troops into Italy was by law a public enemy, so the act was a declaration of civil war against the [[Roman Senate]] and Pompey.

Suetonius has him say *"iacta alea est"* — "the die is cast". Plutarch says he quoted Menander, in Greek: "let the die be cast".

Pompey and most of the Senate abandoned Rome within weeks. The phrase now means passing a point of no return.
`,
    [
      ["Why was crossing the Rubicon an act of war?", "The river was the boundary of Italy; a governor leading an army across it was automatically a public enemy."],
      ["What phrase is attributed to Caesar at the Rubicon?", "“Iacta alea est” — “the die is cast” (Suetonius)."],
    ],
  ),
  concept(
    "augustus",
    "Augustus",
    ROME,
    `
Born Gaius Octavius (63 BC – AD 14), adopted in the will of his great-uncle [[Julius Caesar]], and the first Roman emperor.

At nineteen he raised an army on the strength of a name. He allied with Mark Antony to destroy Caesar's assassins, then fell out with him, and at **Actium** in 31 BC defeated Antony and Cleopatra. In 27 BC he theatrically "restored the Republic" and received the name *Augustus* in return.

His genius was constitutional camouflage. He held no office that was not republican, called himself *princeps* — first citizen — and kept the [[Roman Senate]] busy and honoured. The arrangement is the [[Principate]], and the two centuries of relative peace it began are the [[Pax Romana]].

He ruled for more than forty years, long enough that almost nobody remembered the [[Roman Republic]] working.
`,
    [
      ["At which battle did Octavian defeat Antony and Cleopatra?", "The Battle of Actium, 31 BC."],
      ["In what year did Octavian receive the name Augustus?", "27 BC."],
    ],
  ),
  concept(
    "principate",
    "Principate",
    ROME,
    `
The form of imperial government founded by [[Augustus]] in 27 BC and lasting until the [[Crisis of the Third Century]]. The emperor was *princeps*, "first citizen", ruling through a bundle of republican powers — tribunician power, command of most provinces and legions — rather than an explicit monarchy.

The fiction mattered. The [[Roman Senate]] still met, consuls were still elected, and a good emperor was one who played along. The weakness was succession: with no formal rule, power passed by adoption, by dynasty, or by whichever army moved first.

It was replaced by the openly autocratic **Dominate** under [[Diocletian]].

The precedent was the perpetual dictatorship of [[Julius Caesar (Wikipedia)]], which Augustus was careful not to repeat in name.
`,
    [
      ["What does “princeps” mean, and why did Augustus use it?", "“First citizen”. It let him rule while preserving the appearance of the Republic rather than claiming kingship."],
      ["What was the structural weakness of the Principate?", "It had no formal rule of succession, so power changed hands by adoption, heredity or military force."],
    ],
  ),
  concept(
    "pax-romana",
    "Pax Romana",
    ROME,
    `
The "Roman peace": roughly two centuries of stability from the accession of [[Augustus]] (27 BC) to the death of [[Marcus Aurelius]] (AD 180).

Peace is relative — there were frontier wars, the Jewish revolts and the civil war of AD 69 — but the Mediterranean core was free of large-scale conflict for longer than at any time before or since. Trade moved on safe seas and paved roads, and the empire reached its greatest extent under Trajan in AD 117.

Edward Gibbon called the later part of it the period in which "the condition of the human race was most happy and prosperous". It ended with the [[Antonine Plague]] and the frontier wars of Marcus's reign, and unravelled in the [[Crisis of the Third Century]]. Made possible by the [[Principate]].
`,
    [["What period does the Pax Romana cover?", "About 27 BC to AD 180 — from Augustus to the death of Marcus Aurelius."]],
  ),
  concept(
    "marcus-aurelius",
    "Marcus Aurelius",
    [...ROME, "philosophy"],
    `
Roman emperor from AD 161 to 180, the last of the "Five Good Emperors" and a Stoic philosopher.

He spent most of his reign on campaign: against Parthia in the east (led by his co-emperor Lucius Verus) and then for years against Germanic tribes on the Danube. Returning eastern troops brought the [[Antonine Plague]] with them.

His private notebook, written in Greek in army camps and never meant for publication, survives as the *Meditations*. It is a set of reminders to himself: you control your judgements, not events; do the work in front of you; everything passes.

By making his son Commodus his heir he broke the run of adoptive succession, and his death is the conventional end of the [[Pax Romana]].
`,
    [
      ["In what language did Marcus Aurelius write the Meditations?", "Greek (Koine), as a private notebook during his campaigns."],
      ["When did Marcus Aurelius reign?", "AD 161–180."],
    ],
  ),
  concept(
    "antonine-plague",
    "Antonine Plague",
    [...ROME, "disease"],
    `
A pandemic that swept the Roman Empire from about AD 165 to 180, brought back by soldiers returning from the Parthian campaign during the reign of [[Marcus Aurelius]].

The physician Galen described fever, diarrhoea and a rash that turned into pustules. The disease is usually thought to have been **smallpox**, possibly measles — either way a [[Virus]] meeting a population with no immunity. Estimates of the dead run from 5 to 10 million, perhaps a tenth of the empire.

It thinned the army just as pressure on the Danube frontier grew, and it marks the beginning of the end of the [[Pax Romana]]. The connected Mediterranean world that made Rome rich also made it one disease pool.
`,
    [
      ["Which disease is the Antonine Plague usually thought to have been?", "Smallpox (possibly measles), based on Galen's description of the symptoms."],
      ["How did the Antonine Plague reach the empire?", "With troops returning from the Parthian campaign in the Near East, around AD 165."],
    ],
  ),
  concept(
    "crisis-of-the-third-century",
    "Crisis of the Third Century",
    ROME,
    `
AD 235–284: fifty years in which the Roman Empire nearly ceased to exist. It began with the murder of Severus Alexander by his own troops, and in the half-century that followed more than twenty emperors were recognised, most of them generals raised and then killed by their armies.

Everything failed at once:

- **Civil war** — constant usurpation.
- **Invasion** — Goths across the Danube, Sasanian Persia in the east; the emperor Valerian was captured alive in 260.
- **Fragmentation** — breakaway Gallic and Palmyrene empires.
- **Economic collapse** — the silver coinage debased to almost nothing.

Aurelian reunited the empire in the 270s, and [[Diocletian]] ended the crisis by rebuilding the state on new lines. It marks the end of the [[Principate]] and of whatever remained of the [[Pax Romana]].
`,
    [
      ["What years bound the Crisis of the Third Century?", "AD 235 (murder of Severus Alexander) to 284 (accession of Diocletian)."],
      ["Which Roman emperor was captured alive by the Persians in 260?", "Valerian, by the Sasanian king Shapur I."],
    ],
  ),
  concept(
    "diocletian",
    "Diocletian",
    ROME,
    `
Roman emperor AD 284–305, a soldier of humble Dalmatian origin who ended the [[Crisis of the Third Century]].

His answer to an empire too large for one man was to divide the job. By 293 there were two senior emperors (*Augusti*) and two juniors (*Caesares*) — the **Tetrarchy** — each based near a frontier. He doubled the number of provinces, separated military from civil command, enlarged the army, reformed taxation, and tried to stop inflation with the Edict on Maximum Prices (301), which failed.

He also launched the last and most severe persecution of Christians, in 303. In 305 he did something no emperor had done: he retired voluntarily, to a palace at Split, and reportedly preferred growing cabbages to returning. The open autocracy he created, the Dominate, replaced the [[Principate]].
`,
    [
      ["What was the Tetrarchy?", "Diocletian's system of four co-rulers — two senior Augusti and two junior Caesares — established by AD 293."],
      ["What was unusual about how Diocletian's reign ended?", "He abdicated voluntarily in AD 305 and retired to his palace at Split."],
    ],
  ),

  // ───────────────────────────────────── Biology ─────────────────────────────────────
  concept(
    "dna",
    "DNA",
    [...BIO, "genetics"],
    `
# DNA

Deoxyribonucleic acid: the molecule that stores hereditary information in every cell. Two strands wind around each other in a **double helix**, each a chain of four bases — adenine, thymine, guanine, cytosine — on a sugar–phosphate backbone.

The strands are complementary: **A pairs with T, G pairs with C**. That one rule explains heredity. Separate the strands and each is a template for rebuilding the other, which is how a cell copies its genome before dividing.

## Key facts

- The human genome is about 3.2 billion base pairs; stretched out, the DNA in one cell is roughly two metres long.
- Structure solved in 1953 by Watson and Crick, using X-ray diffraction data from Rosalind Franklin and Maurice Wilkins.
- Only around 1–2% of human DNA codes for protein.

Information flows from DNA to [[RNA]] to protein — the [[Central dogma of molecular biology]] — read three bases at a time by the [[Genetic code]]. Copying errors are [[Mutation|mutations]], the raw material of [[Natural selection]], and [[CRISPR]] now lets us edit the text directly. [[Mitochondrion|Mitochondria]] carry a small genome of their own.
`,
    [
      ["What are the base-pairing rules in DNA?", "Adenine pairs with thymine (A–T); guanine pairs with cytosine (G–C)."],
      ["Who solved the structure of DNA, when, and with whose data?", "James Watson and Francis Crick in 1953, relying on X-ray diffraction data from Rosalind Franklin and Maurice Wilkins."],
      ["Roughly how many base pairs are in the human genome?", "About 3.2 billion (haploid)."],
    ],
  ),
  concept(
    "rna",
    "RNA",
    [...BIO, "genetics"],
    `
Ribonucleic acid: a single-stranded relative of [[DNA]] that uses ribose instead of deoxyribose and **uracil** in place of thymine.

| Type | Job |
| --- | --- |
| mRNA | carries a gene's sequence to the ribosome |
| tRNA | brings the matching amino acid for each codon |
| rRNA | forms the catalytic core of the [[Ribosome]] |

RNA can both store information and catalyse reactions, which is the basis of the **RNA world** hypothesis: early life may have run on RNA alone, before DNA and proteins took over storage and catalysis.

It is less stable than DNA — useful for a message meant to be temporary. Many a [[Virus]] keeps its whole genome in RNA. Central to the [[Central dogma of molecular biology]].
`,
    [
      ["Name two chemical differences between RNA and DNA.", "RNA uses ribose rather than deoxyribose, and uracil instead of thymine (and is usually single-stranded)."],
      ["What is the RNA world hypothesis?", "That early life used RNA both to store genetic information and to catalyse reactions, before DNA and proteins evolved."],
    ],
  ),
  concept(
    "central-dogma-of-molecular-biology",
    "Central dogma of molecular biology",
    [...BIO, "genetics"],
    `
\`\`\`
DNA  ──transcription──▶  RNA  ──translation──▶  protein
\`\`\`

Francis Crick's statement (1958, restated 1970) about the direction of information flow in cells: sequence information passes from nucleic acid to protein, and **never back out of protein**.

Often misquoted as "DNA makes RNA makes protein", which is the common pathway, not the dogma. Reverse transcription ([[RNA]] → [[DNA]], used by retroviruses) and RNA replication do not violate it. What it forbids is protein → nucleic acid.

Translation happens on the [[Ribosome]] using the [[Genetic code]]. Crick later admitted "dogma" was a poor word choice: he meant a hypothesis with little direct evidence, not an article of faith.
`,
    [
      ["What does the central dogma actually forbid?", "Transfer of sequence information from protein back into nucleic acid (or from protein to protein)."],
      ["Does reverse transcription violate the central dogma?", "No. RNA → DNA is permitted; only information flow out of protein is excluded."],
    ],
  ),
  concept(
    "genetic-code",
    "Genetic code",
    [...BIO, "genetics", ...INFO],
    `
The mapping from three-base **codons** in mRNA to amino acids.

| | Count |
| --- | --- |
| Possible codons (4³) | 64 |
| Amino acids encoded | 20 |
| Stop codons | 3 (UAA, UAG, UGA) |
| Start codon | AUG (methionine) |

Because 64 codons specify only 20 amino acids, the code is **degenerate**: most amino acids have several codons, usually differing in the third base. This redundancy is not random. A single-base [[Mutation]] often leaves the amino acid unchanged or swaps it for a chemically similar one, so the code behaves like an error-tolerant scheme in the sense of [[Information theory]].

It is nearly universal across life, which is strong evidence for common descent — and the reason a human gene can be expressed in bacteria. Cracked between 1961 and 1966 by Nirenberg, Khorana and others. Read out on the [[Ribosome]] as part of the [[Central dogma of molecular biology]].
`,
    [
      ["How many codons are there, and how many amino acids do they encode?", "64 codons encoding 20 amino acids, plus 3 stop codons."],
      ["What does it mean that the genetic code is degenerate?", "Most amino acids are specified by more than one codon, typically differing at the third base."],
      ["What is the start codon?", "AUG, which codes for methionine."],
    ],
  ),
  concept(
    "ribosome",
    "Ribosome",
    BIO,
    `
The molecular machine that builds proteins. It reads an mRNA three bases at a time and, with tRNAs as adaptors, links the corresponding amino acids into a chain — a few per second in human cells, up to twenty in bacteria.

It has two subunits made of ribosomal [[RNA]] and dozens of proteins. Crucially, the site that forms the peptide bond is made of RNA, not protein: the ribosome is a **ribozyme**, a fossil of the RNA world.

Bacterial ribosomes (70S) differ enough from eukaryotic ones (80S) that many antibiotics — tetracycline, erythromycin — can jam one and spare the other. The ribosomes inside a [[Mitochondrion]] resemble the bacterial kind, one of the clues behind [[Endosymbiosis]].

The new chain then has to fold: see [[Protein folding]]. Implements the [[Genetic code]].
`,
    [
      ["Why is the ribosome called a ribozyme?", "Its catalytic centre, which forms peptide bonds, is made of ribosomal RNA rather than protein."],
      ["Why can antibiotics target bacterial ribosomes without harming ours?", "Bacterial ribosomes (70S) are structurally different from eukaryotic cytoplasmic ribosomes (80S)."],
    ],
  ),
  concept(
    "protein-folding",
    "Protein folding",
    [...BIO, "biochemistry"],
    `
A protein leaves the [[Ribosome]] as a floppy chain of amino acids and, usually within milliseconds, collapses into a specific three-dimensional shape. The shape is the function.

**Anfinsen's dogma** (1961): the sequence alone determines the structure, which is the state of lowest [[Gibbs free energy]]. The main driving force is the *hydrophobic effect* — burying oily side chains frees the water molecules that were ordered around them, so the [[Entropy]] of the solvent rises even as the chain itself becomes more ordered.

**Levinthal's paradox**: a chain cannot be searching conformations at random; there are far too many. Folding follows a funnel-shaped energy landscape instead.

Misfolding underlies Alzheimer's, Parkinson's and prion diseases. Predicting structure from sequence was an open problem for fifty years until AlphaFold2 largely solved it in 2020. A folded protein that catalyses a reaction is an [[Enzyme]].
`,
    [
      ["What is Anfinsen's dogma?", "A protein's amino-acid sequence alone determines its native three-dimensional structure — the minimum free-energy state."],
      ["What is the main thermodynamic driving force of protein folding?", "The hydrophobic effect: burying non-polar side chains releases ordered water, increasing the solvent's entropy."],
      ["What is Levinthal's paradox?", "A protein has far too many possible conformations to find its fold by random search, yet folds in milliseconds — so folding must be guided."],
    ],
  ),
  concept(
    "enzyme",
    "Enzyme",
    [...BIO, "biochemistry"],
    `
A biological catalyst, almost always a protein. Enzymes speed up reactions by factors of millions or more by stabilising the transition state and so **lowering the activation energy**.

What an enzyme cannot do is change where a reaction ends up. The equilibrium is fixed by the [[Gibbs free energy]] difference between reactants and products; the enzyme only changes how fast you get there, in both directions equally.

Each enzyme has an **active site** shaped for its substrate — "induced fit" rather than a rigid lock and key. Rates are commonly described by Michaelis–Menten kinetics, with \`K_m\` the substrate concentration at half-maximal speed.

Cells drive unfavourable reactions by coupling them, on an enzyme, to [[ATP]] hydrolysis. The shape that makes all this work comes from [[Protein folding]].
`,
    [
      ["How does an enzyme speed up a reaction?", "By stabilising the transition state, which lowers the activation energy."],
      ["Does an enzyme change the equilibrium of a reaction?", "No. It accelerates forward and reverse reactions equally; equilibrium is set by ΔG."],
    ],
  ),
  concept(
    "atp",
    "ATP",
    [...BIO, "biochemistry"],
    `
Adenosine triphosphate, the energy currency of the cell. Hydrolysing its terminal phosphate,

\`\`\`
ATP + H₂O → ADP + Pᵢ        ΔG°′ ≈ −30.5 kJ/mol
\`\`\`

releases [[Gibbs free energy]] that the cell couples to work: muscle contraction, ion pumping, building macromolecules. Under cellular conditions the real value is closer to −50 kJ/mol, because cells keep ATP far from equilibrium with ADP.

The numbers are startling. A human turns over roughly their own body weight in ATP every day, while holding only about 50 g at any moment — each molecule is recycled over a thousand times daily.

Most of it is made in the [[Mitochondrion]] by **ATP synthase**, a rotary motor driven by a proton gradient. This is how living things stay ordered without breaking the second law: they pay for local order by exporting [[Entropy]] as heat. [[Enzyme|Enzymes]] do the coupling.
`,
    [
      ["What is the standard free energy change of ATP hydrolysis?", "About −30.5 kJ/mol (and roughly −50 kJ/mol under cellular conditions)."],
      ["Roughly how much ATP does a human turn over per day?", "About their own body weight, although only ~50 g exists at any moment."],
    ],
  ),
  concept(
    "mitochondrion",
    "Mitochondrion",
    BIO,
    `
The organelle where eukaryotic cells make most of their [[ATP]]. It has two membranes; the inner one is folded into **cristae** and carries the electron transport chain, which pumps protons outward and lets them flow back through ATP synthase. The whole process is oxidative phosphorylation.

Mitochondria are strange for an organelle:

- They have their own small circular genome (about 16,500 base pairs and 37 genes in humans).
- They have their own [[Ribosome|ribosomes]], of the bacterial type.
- They divide by fission, independently of the cell.

All of which makes sense if they were once free-living bacteria — the theory of [[Endosymbiosis]]. In most animals mitochondrial [[DNA]] is inherited only from the mother, which makes it useful for tracing maternal lineages.
`,
    [
      ["What is the main function of the mitochondrion?", "Producing most of the cell's ATP by oxidative phosphorylation."],
      ["How is mitochondrial DNA inherited in humans?", "Maternally — from the mother only."],
    ],
  ),
  concept(
    "endosymbiosis",
    "Endosymbiosis",
    [...BIO, "evolution"],
    `
The theory that [[Mitochondrion|mitochondria]] and chloroplasts descend from free-living bacteria that were engulfed by another cell and stayed.

**Evidence**

- Double membranes, as expected from engulfment.
- Their own circular [[DNA]], more similar to bacterial genomes than to the nucleus.
- Bacterial-type [[Ribosome|ribosomes]], sensitive to the same antibiotics.
- Reproduction by binary fission.

Mitochondria came from an alphaproteobacterium around two billion years ago; chloroplasts later, from a cyanobacterium. Most of the endosymbionts' genes have since moved to the host nucleus — a spectacular case of [[Horizontal gene transfer]].

Lynn Margulis championed the idea in 1967 against heavy scepticism; her paper was reportedly rejected by about fifteen journals. It is now textbook, and arguably the single most important event in the history of complex life after its origin. An example of evolution by merger rather than by gradual [[Natural selection]] alone.
`,
    [
      ["What does the endosymbiotic theory claim?", "That mitochondria and chloroplasts originated as free-living bacteria engulfed by an ancestral host cell."],
      ["Who championed endosymbiotic theory in 1967?", "Lynn Margulis."],
      ["From which bacterial groups do mitochondria and chloroplasts descend?", "Mitochondria from alphaproteobacteria; chloroplasts from cyanobacteria."],
    ],
  ),
  concept(
    "natural-selection",
    "Natural selection",
    [...BIO, "evolution"],
    `
The mechanism of adaptive evolution, proposed independently by Charles Darwin and Alfred Russel Wallace in 1858 and set out in *On the Origin of Species* (1859).

It needs only three ingredients:

1. **Variation** — individuals differ.
2. **Heredity** — offspring resemble their parents.
3. **Differential reproduction** — some variants leave more offspring than others.

Given those, traits that help reproduction become more common, automatically. There is no foresight: selection can only act on variation that already exists, which comes from [[Mutation]] and recombination.

Darwin knew nothing of [[DNA]]; the fusion of selection with genetics in the 1930s–40s is the **modern synthesis**. Selection is not the only evolutionary force — drift, migration and [[Horizontal gene transfer]] matter too. A [[Virus]] evolving around immunity is selection on fast-forward.
`,
    [
      ["What three conditions are sufficient for natural selection?", "Variation among individuals, heritability of that variation, and differential reproductive success."],
      ["Who proposed natural selection alongside Darwin?", "Alfred Russel Wallace; their papers were presented jointly in 1858."],
    ],
  ),
  concept(
    "mutation",
    "Mutation",
    [...BIO, "genetics", "evolution"],
    `
A heritable change in the sequence of [[DNA]] (or of [[RNA]], in RNA viruses).

- **Point mutations** change one base. Thanks to the redundancy of the [[Genetic code]] many are *silent*; others are *missense* (different amino acid) or *nonsense* (premature stop).
- **Insertions and deletions** can shift the reading frame and scramble everything downstream.
- **Large-scale** changes duplicate, delete or rearrange whole stretches of chromosome.

Causes include copying errors, UV light, chemicals and transposons. Human DNA replication, after proofreading and repair, makes about one error per billion bases — roughly 60 new mutations per child.

Most mutations are neutral, some harmful, a few beneficial. They are random with respect to what the organism needs, and they are the raw material on which [[Natural selection]] acts.
`,
    [
      ["What is the difference between silent, missense and nonsense mutations?", "Silent: same amino acid. Missense: a different amino acid. Nonsense: creates a premature stop codon."],
      ["About how many new mutations does each human child carry?", "Roughly 60 (on the order of 10⁻⁸ per base pair per generation)."],
    ],
  ),
  concept(
    "crispr",
    "CRISPR",
    [...BIO, "genetics"],
    `
Originally a bacterial immune system; now the standard tool for editing genomes.

**In nature.** Bacteria that survive infection by a [[Virus]] file a short piece of the invader's [[DNA]] into a region of their own genome called a CRISPR array. Transcribed into [[RNA]], these snippets guide Cas proteins to cut matching DNA if the virus returns — a heritable, adaptive immune memory.

**In the lab.** In 2012 Jennifer Doudna and Emmanuelle Charpentier showed that the Cas9 enzyme can be programmed with a single guide RNA to cut any chosen sequence. The cell's repair machinery then disrupts the gene or, given a template, rewrites it. They shared the 2020 Nobel Prize in Chemistry.

Later variants — base editors and prime editors — change single letters without cutting both strands. The first CRISPR therapy, for sickle-cell disease, was approved in 2023. Editing is a deliberate [[Mutation]].
`,
    [
      ["What is CRISPR's natural function in bacteria?", "An adaptive immune system: stored snippets of viral DNA guide Cas proteins to cut matching invaders."],
      ["Who won the 2020 Nobel Prize in Chemistry for CRISPR–Cas9 genome editing?", "Jennifer Doudna and Emmanuelle Charpentier."],
    ],
  ),
  concept(
    "horizontal-gene-transfer",
    "Horizontal gene transfer",
    [...BIO, "genetics", "evolution"],
    `
The movement of genetic material between organisms other than from parent to offspring. In bacteria it happens three ways:

- **Transformation** — taking up free [[DNA]] from the environment.
- **Transduction** — delivery by a [[Virus]] (a bacteriophage).
- **Conjugation** — direct transfer of a plasmid through a pilus.

It is how antibiotic resistance spreads between species so quickly, and it blurs the base of the tree of life into something more like a web. The migration of genes from the ancestors of mitochondria into the nucleus after [[Endosymbiosis]] is the same process on a grand scale.

It supplies variation for [[Natural selection]] in bulk — whole working genes at once, rather than one [[Mutation]] at a time.
`,
    [["Name the three mechanisms of horizontal gene transfer in bacteria.", "Transformation (uptake of free DNA), transduction (via bacteriophage) and conjugation (plasmid transfer through a pilus)."]],
  ),
  concept(
    "virus",
    "Virus",
    [...BIO, "disease"],
    `
A parasite reduced to the minimum: a genome of [[DNA]] or [[RNA]] in a protein coat, sometimes with a lipid envelope. It has no metabolism and no [[Ribosome|ribosomes]], so it can reproduce only by hijacking a cell's machinery.

Viruses outnumber cells by roughly ten to one, and most infect bacteria (bacteriophages). RNA viruses copy themselves sloppily — a high [[Mutation]] rate is why influenza and HIV evolve so fast under [[Natural selection]].

They matter far beyond disease:

- Phages drove bacteria to evolve [[CRISPR]].
- They shuttle genes between species ([[Horizontal gene transfer]]); about 8% of the human genome is the remains of ancient retroviruses.
- Epidemics have redirected history — smallpox is the leading suspect for the [[Antonine Plague]].

Whether viruses are "alive" is mostly a question about definitions.
`,
    [
      ["Why can't a virus reproduce on its own?", "It has no ribosomes or metabolism, so it must use a host cell's machinery to make its proteins and copy its genome."],
      ["Why do RNA viruses evolve so quickly?", "Their polymerases lack proofreading, giving a very high mutation rate for selection to act on."],
    ],
  ),
];

/**
 * Notes of kind "source", one per capture, as vaults had them before provenance moved onto the
 * notes themselves. Only the `legacy` scenario puts them in the vault; the default sample
 * vault follows the new design and carries the same information as each note's `sources`.
 */
export const legacySourceNotes: SeedNote[] = [
  source(
    "entropy-wikipedia",
    "Entropy — Wikipedia",
    PHYS,
    { url: "https://en.wikipedia.org/wiki/Entropy", app: "Safari", captured: "2026-12-09" },
    `
Captured while reading the Wikipedia article on entropy.

**What the page covers.** The history from Clausius to Boltzmann, the thermodynamic and statistical definitions, entropy in open systems, and applications from chemistry to cosmology.

**Notes written from this capture**

- [[Entropy]]
- [[Second law of thermodynamics]]
- [[Boltzmann's entropy formula]]
- [[Microstates and macrostates]]
- [[Carnot cycle]]
- [[Gibbs free energy]]
- [[Arrow of time]]
`,
  ),
  source(
    "shannon-1948",
    "A Mathematical Theory of Communication (Shannon, 1948)",
    INFO,
    { document: "~/Downloads/shannon1948.pdf", app: "Preview", captured: "2026-12-11" },
    `
Captured from the PDF of Shannon's 1948 paper in the *Bell System Technical Journal*.

**What the paper does.** Defines the bit, models a communication system as source → encoder → channel → decoder, and proves the source coding and noisy-channel coding theorems.

**Notes written from this capture**

- [[Information theory]]
- [[Shannon entropy]]
- [[Channel capacity]]
- [[Data compression]]
- [[Mutual information]]
- [[Kullback–Leibler divergence]]
`,
  ),
  source(
    "maxwells-demon-wikipedia",
    "Maxwell's demon — Wikipedia",
    [...PHYS, ...INFO],
    { url: "https://en.wikipedia.org/wiki/Maxwell%27s_demon", app: "Safari", captured: "2026-12-12" },
    `
Captured while reading about Maxwell's demon.

**What the page covers.** The original thought experiment, Szilard's engine, Landauer's and Bennett's arguments, and recent experimental realisations.

**Notes written from this capture**

- [[Maxwell's demon]]
- [[Landauer's principle]]
- [[Statistical mechanics]]
- [[Heat death of the universe]]
`,
  ),
  source(
    "crisis-of-the-roman-republic-wikipedia",
    "Crisis of the Roman Republic — Wikipedia",
    ROME,
    { url: "https://en.wikipedia.org/wiki/Crisis_of_the_Roman_Republic", app: "Arc", captured: "2026-12-14" },
    `
Captured while reading about the breakdown of the Republic between 133 and 27 BC.

**What the page covers.** The Gracchi, Marius and Sulla, the triumvirates, Caesar's civil war and the rise of Octavian, with the historiographical debate over when the "crisis" really began.

**Notes written from this capture**

- [[Roman Republic]]
- [[Roman Senate]]
- [[Gracchi brothers]]
- [[Marian reforms]]
- [[Sulla]]
- [[Julius Caesar]]
- [[Crossing the Rubicon]]
- [[Augustus]]
`,
  ),
  source(
    "second-punic-war-wikipedia",
    "Second Punic War — Wikipedia",
    ROME,
    { url: "https://en.wikipedia.org/wiki/Second_Punic_War", app: "Arc", captured: "2026-12-15" },
    `
Captured from the article on the war of 218–201 BC.

**What the page covers.** Causes, Hannibal's invasion, the Fabian strategy, the Spanish and African campaigns, and the peace terms.

**Notes written from this capture**

- [[Punic Wars]]
- [[Hannibal]]
- [[Battle of Cannae]]
- [[Scipio Africanus]]
`,
  ),
  source(
    "late-empire-lecture-notes",
    "HIST 210 — Lecture 14: From Principate to Dominate (PDF)",
    ROME,
    { document: "~/Documents/courses/hist210/lecture-14.pdf", app: "Preview", captured: "2026-12-18" },
    `
Captured from lecture slides on the imperial period.

**What the slides cover.** The Augustan settlement, the second-century peak, plague and frontier pressure under Marcus Aurelius, the third-century collapse and Diocletian's reconstruction.

**Notes written from this capture**

- [[Principate]]
- [[Pax Romana]]
- [[Marcus Aurelius]]
- [[Antonine Plague]]
- [[Crisis of the Third Century]]
- [[Diocletian]]
`,
  ),
  source(
    "central-dogma-wikipedia",
    "Central dogma of molecular biology — Wikipedia",
    BIO,
    { url: "https://en.wikipedia.org/wiki/Central_dogma_of_molecular_biology", app: "Safari", captured: "2026-12-19" },
    `
Captured while reading about information flow in cells.

**What the page covers.** Crick's original formulation, the general and special transfers, and common misreadings.

**Notes written from this capture**

- [[Central dogma of molecular biology]]
- [[DNA]]
- [[RNA]]
- [[Genetic code]]
- [[Ribosome]]
- [[Mutation]]
`,
  ),
  source(
    "symbiogenesis-wikipedia",
    "Symbiogenesis — Wikipedia",
    [...BIO, "evolution"],
    { url: "https://en.wikipedia.org/wiki/Symbiogenesis", app: "Safari", captured: "2026-12-21" },
    `
Captured from the article on the endosymbiotic origin of organelles.

**What the page covers.** History of the idea from Mereschkowski to Margulis, the molecular evidence, and secondary endosymbiosis.

**Notes written from this capture**

- [[Endosymbiosis]]
- [[Mitochondrion]]
- [[ATP]]
- [[Horizontal gene transfer]]
- [[Natural selection]]
`,
  ),
  source(
    "crispr-review-pdf",
    "The new frontier of genome engineering with CRISPR-Cas9 (PDF)",
    [...BIO, "genetics"],
    { document: "~/Downloads/doudna-charpentier-2014.pdf", app: "Preview", captured: "2026-12-23" },
    `
Captured from a review article by Doudna and Charpentier (*Science*, 2014).

**What the paper covers.** The biology of CRISPR immunity, how Cas9 finds and cuts its target, and early applications.

**Notes written from this capture**

- [[CRISPR]]
- [[Virus]]
- [[Enzyme]]
- [[Protein folding]]
`,
  ),
];

export type Provenance = { title: string; url: string | null; document: string | null; /** Ids of the notes written from it. */ notes: string[] };

const wikilinkTargets = (body: string): string[] => [...body.matchAll(/\[\[([^\]|#]+)/g)].map((m) => (m[1] ?? "").trim());

/** Where the sample notes came from: one entry per page or document that was captured. */
export const seedProvenance: Provenance[] = [
  ...legacySourceNotes.map((s): Provenance => {
    const byTitle = new Map(seedNotes.map((n) => [n.title, n.id]));
    return {
      title: s.title.replace(/ \(PDF\)$/, ""),
      url: typeof s.frontmatter?.url === "string" ? s.frontmatter.url : null,
      document: typeof s.frontmatter?.document === "string" ? s.frontmatter.document : null,
      notes: wikilinkTargets(s.body).flatMap((t) => byTitle.get(t) ?? []),
    };
  }),
  { title: "Julius Caesar — Wikipedia", url: "https://en.wikipedia.org/wiki/Julius_Caesar", document: null, notes: ["concepts/julius-caesar-wikipedia"] },
];

/**
 * Notes the simulated agent "writes" when captures are processed. Keyed loosely by capture
 * title; when a capture matches none of them the agent takes the next unused one.
 */
export type IncomingNote = SeedNote & { match: RegExp; captureTitle: string; captureUrl: string | null; captureApp: string };

export const incomingNotes: IncomingNote[] = [
  {
    ...concept(
      "kolmogorov-complexity",
      "Kolmogorov complexity",
      [...INFO, "computation"],
      `
The Kolmogorov complexity of a string is the length of the shortest program that prints it. A million zeros has low complexity ("print 0 a million times"); a million random bits has complexity of about a million bits, because no description is shorter than the string itself.

It is the individual-object counterpart of [[Shannon entropy]], which measures the average over a distribution. For typical outputs of a source the two agree, which is why [[Data compression]] works as well as theory says.

Two surprising facts:

- It depends on the programming language only up to an additive constant (the invariance theorem).
- It is **uncomputable**: no algorithm can find the shortest program in general, a close cousin of the halting problem.

Introduced independently by Solomonoff, Kolmogorov and Chaitin in the 1960s. Part of algorithmic [[Information theory]].
`,
      [
        ["What is the Kolmogorov complexity of a string?", "The length of the shortest program (on a fixed universal machine) that outputs the string."],
        ["Can Kolmogorov complexity be computed?", "No. It is uncomputable — there is no general algorithm that finds the shortest program for a given string."],
      ],
    ),
    match: /kolmogorov/i,
    captureTitle: "Kolmogorov complexity — Wikipedia",
    captureUrl: "https://en.wikipedia.org/wiki/Kolmogorov_complexity",
    captureApp: "Safari",
  },
  {
    ...concept(
      "tetrarchy",
      "Tetrarchy",
      ROME,
      `
The "rule of four" set up by [[Diocletian]] in AD 293: two senior emperors, the *Augusti*, each with a junior colleague and designated successor, a *Caesar*. Each took a sector of the frontier — bases at Nicomedia, Sirmium, Milan and Trier — while the empire remained legally one.

It answered the two problems of the [[Crisis of the Third Century]]: no single emperor could be everywhere, and there was no orderly succession. For twenty years it worked.

It failed at the first handover. When Diocletian and Maximian retired in 305, passed-over sons — Constantine and Maxentius — refused to accept it, and by 324 Constantine ruled alone. The famous porphyry statue of the four emperors embracing, now in Venice, shows how the system wanted to be seen. It replaced the [[Principate]].
`,
      [
        ["How was power divided in the Tetrarchy?", "Between two senior emperors (Augusti) and two junior emperors (Caesares), each responsible for a region of the empire."],
        ["Why did the Tetrarchy collapse?", "After the abdications of 305, excluded heirs such as Constantine and Maxentius rejected the appointed succession, leading to civil war."],
      ],
    ),
    match: /tetrarch/i,
    captureTitle: "Tetrarchy — Wikipedia",
    captureUrl: "https://en.wikipedia.org/wiki/Tetrarchy",
    captureApp: "Arc",
  },
  {
    ...concept(
      "citric-acid-cycle",
      "Citric acid cycle",
      [...BIO, "biochemistry"],
      `
Also called the Krebs cycle or TCA cycle: the central hub of metabolism, running in the matrix of the [[Mitochondrion]]. Each turn takes a two-carbon acetyl group, combines it with oxaloacetate to make citrate, and over eight [[Enzyme]]-catalysed steps oxidises it to two CO₂ while regenerating the oxaloacetate.

Per turn it yields 3 NADH, 1 FADH₂ and 1 GTP. Very little [[ATP]] is made directly; the point is to load electrons onto NADH and FADH₂, which then drive the electron transport chain.

Its intermediates are also the starting materials for amino acids, haem and fatty acids, so it is as much a roundabout as an engine. Hans Krebs worked it out in 1937 and received the Nobel Prize in 1953.
`,
      [
        ["Where does the citric acid cycle take place?", "In the mitochondrial matrix (in eukaryotes)."],
        ["What does one turn of the citric acid cycle produce?", "2 CO₂, 3 NADH, 1 FADH₂ and 1 GTP (or ATP)."],
      ],
    ),
    match: /krebs|citric|tca/i,
    captureTitle: "Citric acid cycle — Wikipedia",
    captureUrl: "https://en.wikipedia.org/wiki/Citric_acid_cycle",
    captureApp: "Safari",
  },
  {
    ...concept(
      "partition-function",
      "Partition function",
      PHYS,
      `
\`\`\`
Z = Σᵢ e^(−Eᵢ / k_B T)
\`\`\`

The sum of Boltzmann factors over every state of a system. It looks like a normalising constant — the probability of state \`i\` is \`e^(−Eᵢ/k_BT) / Z\` — but it encodes all of equilibrium thermodynamics.

Take derivatives of \`ln Z\` and out come the average energy, the pressure, the heat capacity and the [[Entropy]]. The free energy is simply \`F = −k_B T ln Z\`.

The letter stands for *Zustandssumme*, "sum over states". It is the workhorse of [[Statistical mechanics]], and a direct generalisation of counting [[Microstates and macrostates|microstates]] to systems that exchange energy with their surroundings.
`,
      [
        ["Write the canonical partition function.", "Z = Σ e^(−Eᵢ / k_B T), summed over all states i."],
        ["How is the Helmholtz free energy obtained from Z?", "F = −k_B T ln Z."],
      ],
    ),
    match: /partition|statistical mechanics/i,
    captureTitle: "Partition function (statistical mechanics) — Wikipedia",
    captureUrl: "https://en.wikipedia.org/wiki/Partition_function_(statistical_mechanics)",
    captureApp: "Safari",
  },
];
