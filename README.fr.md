# Régie

*[English](README.md) · Français*

Un outil en ligne de commande pour Linux qui **lit les pistes d'un morceau et propose un mix** :
un fader et un panoramique pour chaque piste, des coupe-bas, quelques coupes qui dégagent la voix,
et un suivi du fader qui tient la voix face à ce qui joue derrière elle. Il écrit le résultat dans
un fichier **DAWproject**, que Bitwig Studio ouvre comme un projet ordinaire : chaque décision est
un fader, une bande d'égaliseur ou un point d'automation qu'on peut déplacer à la main.

Il travaille hors ligne, sur tout le morceau à la fois. Il ne juge pas si un mix sonne bien : il
amène les pistes à un point de départ équilibré selon les mesures de la recherche publiée sur le
mixage, et laisse le goût à la personne qui mixe.

## État du projet

Régie est tout neuf. Ce qui a été vérifié à ce jour :

- Par les tests automatiques (40) : la mesure du volume perçu sur le signal d'essai de l'EBU
  Tech 3341 et les coefficients imprimés dans l'UIT-R BS.1770, les filtres, la lecture des
  fichiers WAV, l'archive, et les décisions sur un morceau synthétique de neuf pistes.
- Le fichier de projet est valide selon le schéma XML de DAWproject 1.0 (`xmllint`), et son
  archive est lue par `unzip` et par Python.
- **Il n'a jamais été ouvert dans Bitwig Studio, ni dans aucun autre hôte.** La disposition du
  fichier suit l'exemple de la spécification et ce qu'un autre convertisseur écrit pour Bitwig,
  mais on ne sait pas encore si l'hôte lit les bandes de l'égaliseur, ni comment il dessine
  l'automation.
- **Il n'a tourné que sur un morceau synthétique**, fabriqué par l'outil lui-même (`--demo`).
  Aucun vrai multipiste n'y est passé, et personne n'a écouté ce qu'il propose.

## Utilisation

```sh
regie ~/pistes/mon-morceau              # chaque fichier .wav du dossier est une piste
regie ~/pistes/mon-morceau --bpm 96     # le tempo du morceau, pour que le projet suive ses mesures
```

Exportez depuis l'hôte un fichier WAV par piste, tous à partir du même point et à la même
fréquence d'échantillonnage. Nommez les fichiers d'après ce qu'ils contiennent : le rôle d'une
piste est lu dans son nom.

Dans `~/pistes/mon-morceau/regie/`, l'outil écrit :

| Fichier | Ce que c'est |
|---|---|
| `mon-morceau.dawproject` | Le projet. Dans Bitwig Studio : Fichier › Ouvrir, ou déposez le fichier sur la fenêtre. |
| `apres.wav` | Le mix proposé, pour l'écouter tout de suite. |
| `avant.wav` | Les pistes additionnées telles quelles, ramenées au même volume, pour comparer honnêtement. |
| `rapport.txt` | Ce qui a été décidé pour chaque piste, et le mix mesuré avant et après. |

Pour l'essayer sans rien exporter :

```sh
regie --demo /tmp/essai && regie /tmp/essai
```

### Options

| Option | Effet |
|---|---|
| `-o`, `--out <dossier>` | Où écrire. Par défaut : `regie` dans le dossier des pistes. |
| `--bpm <tempo>` | Tempo du projet, 120 par défaut. Le son n'est pas étiré ; le tempo place l'automation, donc ne le changez pas ensuite dans l'hôte. |
| `--role <mot>=<rôle>` | Rôle des pistes dont le nom contient ce mot, quand le nom ne le dit pas. Rôles : `voix`, `choeurs`, `kick`, `snare`, `batterie`, `basse`, `guitare`, `claviers`, `autre`. Peut être donnée plusieurs fois. |
| `--ride lead\|all\|none` | Suivi du fader : sur la voix (par défaut), sur toutes les pistes, ou aucun. |
| `--no-filters` | Pas de coupe-bas. |
| `--no-eq` | Pas de coupes pour dégager la voix et la grosse caisse. |
| `--no-pan` | Tout reste au centre. |
| `--peak <dB>` | Où placer la plus haute crête du mix, −6 dBFS par défaut. |
| `--link` | Laisse le son où il est : le projet pointe vers les fichiers au lieu d'en contenir une copie. |
| `--lang fr\|en` | Langue du rapport. Par défaut : celle du système. |

### Rôles

Le rôle est lu dans les mots du nom de fichier, en français ou en anglais : `Kick`, `Grosse
caisse`, `Snare`, `OH`, `HiHat`, `Batterie`, `Bass`, `Basse`, `Gtr`, `Guitare`, `Piano`, `Synth`,
`Nappe`, `Vox`, `Voix`, `Chant`, `Lead`, `BV`, `Chœurs`, `Double`… Un instrument l'emporte sur
« lead » à côté de lui (« Lead Guitar » est une guitare), et un chœur sur une voix. Un nom qui ne
dit rien donne le rôle « autre », sauf si presque tout le son est sous 180 Hz : la piste est alors
prise pour une basse, ou pour une grosse caisse si elle arrive par coups brefs, et le rapport
signale que le rôle a été deviné.

**Vérifiez d'abord les rôles dans le rapport.** Tout le reste en découle.

## Ce qu'il décide, et sur quelle base

1. **Coupe-bas.** La fréquence de coupure se place une demi-octave sous le centre du tiers
   d'octave le plus bas qui contient un peu de l'énergie de la piste (0,3 %), et jamais au-dessus
   de 100 Hz. La basse et la grosse caisse n'en reçoivent pas ; une voix est nettoyée sous 80 Hz
   quoi qu'elle y contienne. 100 Hz à 12 dB par octave sur tout sauf basse et grosse caisse est la
   règle de De Man et Reiss (2013) ; Pestana et Reiss (2014) n'ont trouvé aucune raison de filtrer
   toutes les pistes pareil, d'où une coupure qui suit la piste.
2. **Équilibre.** Le volume perçu de chaque piste est mesuré selon l'UIT-R BS.1770, dans la
   variante que Pestana, Reiss et Barbosa (2013) ont trouvée plus proche de ce qu'entendent les
   auditeurs sur des pistes seules (un plateau de 10 dB, des blocs de 300 ms). Les pistes partent
   à volume égal, ce que des auditeurs ont jugé proche d'un équilibre fait à la main (Mansbridge,
   Finn et Reiss, 2012), avec les écarts moyens mesurés sur 64 mixes d'ingénieurs (De Man, Leonard,
   King et Reiss, 2014) : basse +1,5 LU par rapport à la piste moyenne, grosse caisse −2, caisse
   claire −6, reste de la batterie −1,5. Cette étude ne les a pas trouvés significativement
   différents entre eux, avec 3,5 à 6 LU d'écart entre ingénieurs : c'est un point de départ.
3. **La voix** est mise à égalité avec la somme de tout le reste pendant qu'elle chante (0 LU) :
   « en moyenne la voix est aussi forte que la somme de toutes les autres pistes » (Pestana et
   Reiss) ; l'étude de 2014 a mesuré −2,7 ± 1,6 LU par rapport au mix entier, soit +0,6 LU par
   rapport au reste.
4. **De la place pour la voix.** Là où une autre piste arrive à moins de 6 dB de la voix dans un
   tiers d'octave entre 300 Hz et 5 kHz pendant que les deux jouent, elle y reçoit une coupe : la
   moitié du dépassement, 3 dB au plus, avec un Q de 2. De même entre grosse caisse et basse de 40
   à 160 Hz. L'équilibre est ensuite refait. La profondeur est celle de De Man et Reiss, le Q celui
   de Hafezi et Reiss (2015).
5. **Suivi du fader de la voix.** Les voix sont « tenues à un écart de volume constant par rapport
   à l'accompagnement » (Pestana et Reiss) : le volume de la voix face à son accompagnement est lu
   sur 3 secondes tout au long du morceau, et le fader reprend 70 % de ce dont il s'écarte, ±3 dB
   au plus. Entre deux phrases, il rejoint l'endroit où la suivante en aura besoin. La courbe est
   écrite en quelques points, au demi-décibel, comme une main l'aurait tracée. Avec `--ride all`,
   les autres pistes sont égalisées autour de leur propre niveau (40 %, ±1,5 dB), sans devenir
   plus fortes ni plus faibles dans l'ensemble.
6. **Panoramiques.** Grosse caisse, caisse claire, basse et voix restent au centre, ainsi que les
   fichiers stéréo et les pistes dont le poids est sous 200 Hz. Les autres partent à gauche et à
   droite rôle par rôle, la plus forte d'abord et chacune du côté le plus léger, pour que les deux
   côtés pèsent autant (les tubes les tiennent à 0,8 dB près, Pestana et Reiss).
7. **Niveau de l'ensemble.** Tous les faders bougent de la même quantité pour que le mix culmine à
   −6 dBFS. Faders et coupes sont au demi-décibel.

Les chiffres sont dans `Rules`, dans `src/mix.rs`, chacun avec sa source ; ceux qui n'en ont pas
sont marqués comme un choix : l'écart des chœurs (−3 LU), ce qu'un rôle perd quand plusieurs
pistes le jouent, les bandes et la marge de la règle de masquage, la part du suivi, les largeurs
des panoramiques, la crête du mix.

La voix face à son accompagnement, telle que la donne le rapport, est mesurée sur le son écrit :
les voix et le reste sont rendus séparément, et ce qui s'entend a le dernier mot sur le fader de
la voix.

## Limites

- **Rien n'est jugé à l'oreille.** L'outil amène un mix là où les mesures le disent équilibré.
  Dans les tests d'écoute publiés, les équilibres et panoramiques automatiques approchaient ceux
  d'ingénieurs sur de courts extraits ; les égaliseurs de masquage bridés ne faisaient pas de
  différence audible ; aucun de ces tests ne porte sur un morceau entier avec son automation.
- **Pas de compression, pas de réverbération, pas de départs, pas de groupes.** Seulement des
  faders, des panoramiques, des filtres et un suivi de fader.
- **Les rôles viennent des noms.** Une piste mal nommée est mal mixée.
- **L'outil ne connaît pas la loi de panoramique de l'hôte.** `apres.wav` est rendu avec une loi à
  puissance constante qui ne touche pas au centre. Si l'hôte baisse plutôt une piste écartée, les
  pistes sur les côtés y sortent jusqu'à 2,5 dB plus faibles que dans `apres.wav`.
- **L'égaliseur est écrit comme l'égaliseur générique du format.** La façon dont l'hôte le
  traduit dans son propre égaliseur lui appartient ; les coupes sont larges et peu profondes, donc
  une petite différence de forme compte peu, mais ce n'est pas vérifié.
- **Le masquage est calculé d'après la puissance de chaque piste par tiers d'octave**, comme si
  les pistes s'additionnaient simplement. Deux micros sur un même instrument ne le font pas.
- **Le tempo est fixe.** L'automation est placée en temps musical au tempo donné ; un morceau à
  tempo variable, ou un projet dont on change le tempo ensuite, la décale.
- Fichiers WAV uniquement (PCM de 8 à 32 bits, ou flottant), tous à la même fréquence
  d'échantillonnage, un ou deux canaux (au-delà, seuls les deux premiers sont gardés). L'archive
  contient 4 Go au plus : au-delà, utilisez `--link`.

## Installation depuis les sources

Il faut [Rust](https://rustup.rs) 1.88 ou plus récent. Rien d'autre : l'outil n'a pas d'interface
et ne demande aucune bibliothèque du système.

```sh
cargo install --path .        # place `regie` dans ~/.cargo/bin
```

## Développement

```sh
cargo test                    # les tests
cargo run --release -- --demo /tmp/essai && cargo run --release -- /tmp/essai
```

`src/mix.rs` contient les décisions et leurs chiffres ; `src/loudness.rs`, `src/spectrum.rs` et
`src/filters.rs` les mesures ; `src/roles.rs` la lecture des noms ; `src/dawproject.rs` et
`src/zip.rs` le fichier de projet ; `src/report.rs` le rapport dans les deux langues ;
`src/demo.rs` le morceau synthétique.

## Sources

- UIT-R BS.1770-4, *Algorithms to measure audio programme loudness and true-peak audio level* ;
  EBU Tech 3341.
- P. Pestana, J. Reiss, Á. Barbosa, « Loudness measurement of multitrack audio content using
  modifications of ITU-R BS.1770 », AES 134, 2013.
- P. Pestana, J. Reiss, « Intelligent audio production strategies informed by best practices »,
  53ᵉ conférence de l'AES, 2014.
- B. De Man, B. Leonard, R. King, J. Reiss, « An analysis and evaluation of audio features for
  multitrack music mixtures », ISMIR 2014.
- B. De Man, J. Reiss, « A knowledge-engineered autonomous mixing system », AES 135, 2013.
- S. Mansbridge, S. Finn, J. Reiss, « Implementation and evaluation of autonomous multi-track
  fader control », AES 132, 2012 ; « An autonomous system for multitrack stereo pan positioning »,
  AES 133, 2012.
- E. Perez-Gonzalez, J. Reiss, « Automatic mixing: live downmixing stereo panner », DAFx-07.
- S. Hafezi, J. Reiss, « Autonomous multitrack equalization based on masking reduction », JAES 63,
  2015.
- D. Ward, J. Reiss, C. Athwal, « Multitrack mixing using a model of loudness and partial
  loudness », AES 133, 2012.
- [DAWproject](https://github.com/bitwig/dawproject), version 1.0.

## Licence

GPL-3.0-or-later, voir [LICENSE](LICENSE).
