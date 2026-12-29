# Régie

*[English](README.md) · Français*

![Régie](docs/regie.fr.png)

Un outil pour Linux, avec une fenêtre et une ligne de commande, qui **lit les pistes d'un morceau
et propose un mix** :
un fader et un panoramique pour chaque piste, des coupe-bas, quelques coupes qui dégagent la voix,
et un suivi du fader qui tient la voix face à ce qui joue derrière elle. Il écrit le résultat dans
un fichier **DAWproject**, que Bitwig Studio ouvre comme un projet ordinaire : chaque décision est
un fader, une bande d'égaliseur ou un point d'automation qu'on peut déplacer à la main.

Il travaille hors ligne, sur tout le morceau à la fois. Il ne juge pas si un mix sonne bien : il
amène les pistes à un point de départ équilibré selon les mesures de la recherche publiée sur le
mixage, et laisse le goût à la personne qui mixe.

## État du projet

Régie est jeune, et c'est le travail d'une personne avec un morceau sous la main. Ce qui a été
vérifié à ce jour :

- Par les tests automatiques (91) : la mesure du volume perçu sur le signal d'essai de l'EBU
  Tech 3341 et les coefficients imprimés dans l'UIT-R BS.1770, les filtres, la lecture des
  fichiers WAV, l'archive, les décisions sur un morceau synthétique de neuf pistes, le calage
  des voix sur des syllabes synthétiques, et le son à travers les cinq plugins avec l'état écrit
  pour chacun.
- Le fichier de projet est valide selon le schéma XML de DAWproject 1.0 (`xmllint`).
- **Dans Bitwig Studio, sur un vrai morceau** (une guitare et une voix) : le projet s'ouvre, les
  plugins se chargent avec leur état, la voix coupée joue avec ses fondus, et un projet Bitwig
  enregistré est mixé de nouveau à côté de l'original, qui n'est jamais écrasé.
- **Écouté là par son auteur**, et corrigé d'après ce qui s'entendait : la découpe et la justesse
  de la voix, le calage de la guitare, les respirations, la réverbe à plaque.
- **Aucune grosse session n'y est encore passée** : rien avec une vraie batterie, une basse et
  beaucoup de pistes.
- La fenêtre a été vérifiée sur des captures d'écran dans les deux langues.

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
| `--bpm <tempo>` | Tempo du morceau, 120 par défaut. Le son n'est pas étiré ; le tempo place l'automation, donc ne le changez pas ensuite dans l'hôte. Donné, les voix sont calées. |
| `--align <%>` | Part du chemin que les voix font vers la grille, 50 par défaut ; 0 pour aucun. |
| `--plate <%>` | Part de la réverbe à plaque Tôle posée sur les voix, après le compresseur : point de départ « voix proche », durée de deux temps au tempo du morceau (entre 0,9 et 2,5 s). 15 par défaut ; 0 pour aucune. |
| `--tone <g,b,m,a>` | Ce qui est donné à tout le mix dans les graves, les bas-médiums, les médiums et les aigus, en dB (de −6 à 6) : ce que propose la comparaison à une référence. |
| `--no-takes` | Ne pas mettre au même niveau les prises d'une piste faite de plusieurs (comping). Par défaut, dans un projet Bitwig, chaque prise d'une voix est ramenée au niveau des autres par un palier du fader au raccord (4 dB au plus), puis le fader suit. |
| `--breaths <dB>` | Ce dont le fader d'une voix descend sur chacune de ses respirations, par des points d'automation : elles restent dans la prise, moins fortes. 6 par défaut ; 0 pour les laisser à Épure. Il faut les plugins pour les trouver. |
| `--reference <f>` | Un morceau dont vous aimez le mix, pour y comparer le vôtre : un fichier (WAV, ou tout format que lit `ffmpeg`) ou le nom d'une référence déjà mesurée. La comparaison s'affiche après le rapport. |
| `--listen <nom>` | Mesure ce que joue l'ordinateur (un titre en streaming) et le garde sous ce nom ; Entrée pour terminer. |
| `--tight <%>` | Part du chemin que les instruments qui s'écartent du clic font vers lui, par un léger étirement, 100 par défaut ; 0 pour aucun. |
| `--grid 8\|16` | Grille du calage : croches ou doubles croches (par défaut). |
| `--voice <style>` | Traitement des voix : `naturel` (par défaut), `moderne`, `vintage`, `intime`, `parle`. |
| `--amount <%>` | Dose de ce traitement, 100 par défaut, de 0 à 150. |
| `--tune <%>` | Part du chemin que les notes font vers leur gamme dans Tessiture, 50 par défaut ; 0 ne pose pas Tessiture. |
| `--key <note>` | Gamme majeure des voix, par sa tonique (`mi`, `fa#`, `sib`) ; un morceau mineur se donne par son relatif majeur. Par défaut, lue dans ce qui est chanté. |
| `--no-plugins` | Ni Tessiture, ni Épure, ni Relief sur les pistes. |
| `--role <mot>=<rôle>` | Rôle des pistes dont le nom contient ce mot, quand le nom ne le dit pas. Rôles : `voix`, `choeurs`, `kick`, `snare`, `batterie`, `basse`, `guitare`, `claviers`, `autre`. Peut être donnée plusieurs fois. |
| `--ride all\|lead\|none` | Suivi du fader : sur toutes les pistes (par défaut), sur la voix seule, ou aucun. |
| `--ride-depth <%>` | Ampleur du suivi, 100 par défaut (±3 dB sur la voix, ±1,5 dB ailleurs), de 50 à 200. |
| `--no-filters` | Pas de coupe-bas. |
| `--no-eq` | Pas de coupes pour dégager la voix et la grosse caisse. |
| `--pan <mot>=<place>` | Panoramique des pistes dont le nom contient ce mot : `G` ou `D` et 0 à 100 (`G40`, `D60`), ou `C`. Les autres se placent autour. |
| `--no-pan` | Tout reste au centre, sauf les panoramiques demandés. |
| `--no-thin` | Pas de coupes là où plusieurs pistes s'empilent dans la même bande. |
| `--no-depth` | Chœurs et claviers aussi brillants que le reste. |
| `--peak <dB>` | Où placer la plus haute crête du mix, −6 dBFS par défaut. |
| `--project <fichier>` | Remixe de zéro un projet enregistré par l'hôte ; voir plus bas. |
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

La lecture est tolérante : un mot de rôle est trouvé à côté d'un numéro ou d'un prénom
(`voix_Philippe`, `Voix2`, `voie2`), et une faute de frappe dans un mot de cinq lettres ou plus
est pardonnée (`guiatre`, `Vocla`) ; le rapport dit alors que le rôle a été lu sur un mot
approchant.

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
6. **Panoramiques, d'après les spectres.** Grosse caisse, caisse claire, basse et voix restent au
   centre, ainsi que les fichiers stéréo larges et les pistes dont plus de la moitié de l'énergie
   est sous 200 Hz, qui sur un côté feraient pencher le grave. Les autres sont placées une à une,
   la plus forte d'abord, chacune du côté où elle couvre le moins ce qui y joue déjà, bande par
   bande : deux pistes qui partagent un registre finissent séparées, quels que soient leurs rôles.
   Là où aucun côté n'est plus dégagé, la piste va du côté le moins chargé, pour que les deux
   côtés pèsent autant (les tubes les tiennent à 0,8 dB près, Pestana et Reiss). Un fichier large
   qui penche déjà d'un côté y compte. Le rapport dit pourquoi une piste est restée au centre.
   **La personne qui mixe a le dernier mot** : `--pan mot=G40`, ou un glissement sur le
   panoramique dans la fenêtre (un double-clic rend le choix), fixe une piste, et les autres se
   placent autour.
7. **Niveau de l'ensemble.** Tous les faders bougent de la même quantité pour que le mix culmine à
   −6 dBFS. Faders et coupes sont au demi-décibel.

Les chiffres sont dans `Rules`, dans `src/mix.rs`, chacun avec sa source ; ceux qui n'en ont pas
sont marqués comme un choix : l'écart des chœurs (−3 LU), ce qu'un rôle perd quand plusieurs
pistes le jouent, les bandes et la marge de la règle de masquage, la part du suivi, les largeurs
des panoramiques, la crête du mix.

La voix face à son accompagnement, telle que la donne le rapport, est mesurée sur le son écrit :
les voix et le reste sont rendus séparément, et ce qui s'entend a le dernier mot sur le fader de
la voix.

## Le spectre, les panoramiques et la profondeur

Au-delà des coupes qui dégagent la voix et la grosse caisse :

- **Une piste sur un côté couvre moins le centre.** Les panoramiques sont décidés avant les
  coupes, et une piste compte jusqu'à 3 dB de moins face à la voix quand elle est tout à fait sur
  un côté. Qu'un son masque moins depuis une autre direction est établi ; ce chiffre pour deux
  enceintes est un choix.
- **Accumulations.** Là où une bande de tiers d'octave du mix, entre 120 Hz et 6 kHz, dépasse de
  plus de 4 dB les bandes à une octave autour d'elle, avec au moins deux pistes qui en apportent
  chacune un quart, la piste qui y compte le moins est coupée de la moitié du dépassement, 2 dB
  au plus, jamais la voix. Des choix.
- **Profondeur.** Les chœurs et les claviers passent derrière : leur aigu est baissé de 1,5 et
  1 dB au-dessus de 8 kHz, en plus de leur niveau plus bas. Sans réverbération, que Régie ne pose
  pas, c'est toute la profondeur qu'il y a.

## La fenêtre

`regie-gui` fait le même travail dans une fenêtre. Déposez-y le dossier des pistes (ou ouvrez-le
par le bouton) : chaque piste montre son rôle, que vous corrigez dans une liste, son fader, son
panoramique, ses plugins et ses filtres, et le suivi de son fader au fil du morceau. Les réglages
sont à gauche, en groupes qui se replient d'un clic sur leur titre (le panneau entier se masque aussi), et chaque changement refait le mix. Sous les chiffres du mix, trois onglets : **Pistes**, **Remarques** (ce qu'il faut savoir ou vérifier, avec leur nombre) et **Référence**. Quand la fenêtre est étroite, chaque piste passe sur deux lignes au lieu d'être coupée ; `REGIE_ZOOM=1.25 regie-gui` agrandit le tout. En bas, **écoutez le mix
avant et après** au même volume (Espace lance, Tab bascule, un clic sur la vue du morceau ou ← → y déplace la lecture, Début revient au départ ; un témoin dit si ce que vous entendez suit déjà les réglages affichés), et écrivez le
projet. La fenêtre est en français ou en anglais, et « Morceau d'essai » charge le morceau
synthétique pour l'essayer.

## Entendre chaque décision

Juger un mix en bloc ne dit pas ce qui plaît ou déplaît. Dans la fenêtre :

- les **écouteurs à côté d'un réglage** font entendre le mix **sans** cette seule décision
  (la plaque, la justesse, le suivi du fader, la bande du master…), au même volume : en bas,
  « Sans » et « Avec » prennent la place de « Avant » et « Après », et Tab bascule de l'un à
  l'autre au même endroit du morceau ;
- les **écouteurs au bout d'une piste** la font entendre seule : « Brute », telle qu'est son
  fichier, et « Traitée », telle qu'elle entre dans le mix (plugins, filtres, fader,
  panoramique), au même volume ;
- un bandeau dit ce qui est écouté ; « Revenir au mix » ou Échap rend « Avant / Après ». Si un
  réglage change entre-temps, l'écoute est refaite sur le nouveau mix.

Chaque étape du traitement d'une piste (calage, justesse, nettoyage, compression, plaque) et la
bande du master sont gardées en mémoire : changer un réglage ne refait que ce qui en dépend. Sur
un projet de deux pistes de quatre minutes, le premier mix prend une vingtaine de secondes, un
mix « sans la plaque » six.

### La plaque suit ce qui joue derrière la voix

Sans rien pour la couvrir, la même réverbe s'entend bien plus : une intro où la voix est seule
sonne noyée avec le dosage qui convient une fois la guitare entrée. Régie lit donc le niveau de
l'accompagnement au fil du morceau et baisse la part de plaque là où il se tait
(`--plate-alone`, 50 % par défaut : une plaque de 15 % descend à 7,5 %), puis la remonte en deux
à trois secondes quand il revient. Dans le projet, c'est une automation du bouton « Mix » de
Tôle, sur la piste de la voix : elle se redessine à la main. À 100 %, la part reste la même
partout.

### Le jeu frappé

Une guitare dont le pouce marque le temps sur les cordes, une basse slappée : des coups brefs,
dix à vingt décibels au-dessus des notes, et inégaux. Le compresseur habituel, lent, les laisse
passer et baisse les notes qui suivent. Régie compte ces coups ; s'il y en a (au moins trente par
minute, 8 dB au-dessus des notes, 3 dB d'écart entre un coup fort et un coup ordinaire), Relief
est posé autrement : lecture des crêtes, 3 ms d'avance, attaque de 0,5 ms, retour en 60 ms, taux
6:1, seuil sur un coup ordinaire. Les coups ordinaires et les notes restent tels que joués, les
coups trop forts sont ramenés près des autres. Comme ce sont eux qui fixaient la crête du mix,
tout le mix y gagne en volume, et la bande du master est moins poussée.

### Deux micros sur un instrument

Une guitare prise par deux micros donne deux pistes du même jeu : l'une un peu en retard, son
micro étant plus loin, et parfois en polarité inversée. Additionnées telles quelles, leurs graves
ne s'ajoutent pas, ou se creusent. Régie compare les pistes de même rôle : si leurs attaques se
suivent à un écart constant de moins de 5 ms, ce sont deux micros. La piste en retard est alors
avancée, et retournée si elle est à l'envers ; le projet joue ce fichier corrigé. Les deux sont
étirées ensemble quand elles sont ramenées au clic, reçoivent le même suivi de fader, ne sont pas
amincies l'une contre l'autre, et vont une de chaque côté (à 50 %) : leurs graves, remis en
phase, restent au centre. Un panoramique demandé pour l'une des deux l'emporte.

### Le bourdonnement des bas-médiums

Entre 150 et 350 Hz, une bande qui dépasse de plus de 4 dB la pente du spectre de la piste
elle-même est coupée de la moitié de ce dépassement, 4 dB au plus, en cloche large. Seuls les
sons qui remplissent le spectre sont concernés : une note seule ou un tambour ne sont pas un
bourdonnement. Ni les voix, ni la basse, ni la grosse caisse. `--no-eq` l'enlève.

### Un instrument seul

Sans voix, et avec un seul instrument (une piste, ou ses deux micros), la plaque Tôle va sur
lui, à la part qu'une voix garde quand rien ne joue derrière elle (`--plate` × `--plate-alone`).

## Le master : Bobine

Le mix entier passe par Bobine, la machine à bande, posée et réglée sur le master du projet
(`--master colle|propre|lampes|aucune`, « colle » par défaut) :

- **colle légère** : 15 pouces par seconde et le compresseur doux avant la bande ;
- **bande propre** : 30 pouces par seconde sur bande moderne, la plus neutre ;
- **lampes** : le limiteur à lampes avant la bande, sur sa position lente.

L'entrée est réglée comme le ferait le bouton « Auto » du plugin, sur les passages forts du mix ;
la sortie ramène la crête où elle a été demandée. La bande arrondit les pointes : à crête égale
le mix sonne nettement plus fort (7 dB de plus sur un guitare-voix très dynamique avec « colle »,
5 avec « lampes », 3 avec « propre »). C'est une couleur, à juger à l'oreille avec les écouteurs
du réglage. Dans un projet Bitwig rouvert, les appareils qui étaient sur le master restent
éteints, et Bobine vient après eux.

## Pour le mastering

Régie ne masterise pas, mais l'onglet **Mastering** et la fin du rapport disent où en est le mix
avant cette étape :

- le **spectre du mix** par tiers d'octave, de 25 Hz à 16 kHz : le mix proposé, les pistes telles
  quelles, et le morceau de référence s'il y en a un ;
- le **volume** et ce qui manque pour celui des plateformes (−14 LUFS, crête vraie sous −1 dBTP),
  avec ce qu'un limiteur devrait retirer pour y arriver : jusqu'à 3 dB il ne s'entend pas,
  au-delà de 6 il vaut mieux tenir les pointes dans le mix ;
- la **crête vraie**, lue entre les échantillons, et la marge qui reste ;
- la **dynamique** (plage du volume, hauteur des crêtes) ;
- l'**équilibre des fréquences** : contre le morceau de référence, ou à défaut la pente du spectre
  contre celle des disques du commerce (environ 2 dB par octave en tiers d'octave ; Pestana et
  al., 2013) ;
- la **stéréo** : tenue en mono, largeur du grave ;
- l'ordre des appareils sur le master et l'export.

Ce sont des mesures et des usages, pas un jugement.

## Les voix calées

Avec un tempo donné (`--bpm`, ou le champ en bas de la fenêtre), les voix sont **coupées à leurs
silences et chaque morceau glisse vers la ligne la plus proche de la grille**, de la part demandée
(`--align`, 50 % par défaut), avec un fondu de 5 ms de chaque côté d'une coupe. Dans le projet,
chaque morceau est un clip à part sur la piste, que vous pouvez encore déplacer.

**Les instruments sont ramenés sur la grille** là où ils s'en écartent au fil du morceau
(`--tight`, « Calage des instruments », 100 % par défaut). L'écart est lu sur leurs attaques,
passage par passage (12 s autour de chaque instant) ; le son est glissé d'autant par un étirement
de moins d'un pour cent, qui garde la hauteur (WSOLA) : chaque coup garde sa place parmi ses
voisins, c'est le passage entier qui revient sur le clic. Les voix, elles, ne sont pas étirées :
leurs morceaux suivent les instruments avec lesquels elles ont été chantées. Le projet joue alors
une copie recalée de la piste, écrite dans le dossier `recalées` ; un écart qui reste sous 10 ms
est laissé tel quel.

- Aucune voix n'est étirée. Seul bouge ce qu'un creux profond du niveau sépare de ses voisins : des mots
  et des phrases, pas les syllabes d'une phrase tenue, qu'un glissement casserait. À l'intérieur
  d'une phrase, le temps de chaque note se règle dans Tessiture.
- Un départ déjà à moins de 10 ms de sa ligne est laissé tel quel, et un départ plus loin que
  35 % du pas (80 ms au plus) est pris pour chanté entre les lignes exprès.
- La grille n'est pas crue sur parole : son pas vient du tempo, mais la place de ses lignes est
  lue sur ce que jouent les autres pistes. **Si elles ne jouent pas sur une grille de ce tempo,
  rien n'est déplacé** et le rapport le dit. Un morceau enregistré sans clic, dont le tempo
  dérive, est donc laissé tel quel.

## Les plugins, réglés

Régie lie le code de **Tessiture, Épure, Relief, Tôle et Bobine** eux-mêmes. Le son d'une piste passe par eux
ici, avec les réglages qui sont ensuite écrits dans le projet comme plugins CLAP avec leur état :
ce qui est mesuré et rejoué dans la fenêtre est ce qu'ils font. Dans l'hôte, ils s'ouvrent sur ces
réglages, à ajuster ou à couper.

- **Voix et chœurs** : Tessiture (les notes sont ramenées vers leur gamme de la part demandée par
  `--tune` ; la gamme est celle donnée par `--key` ou choisie dans la fenêtre, sinon la gamme
  majeure, ou sa relative mineure, qui contient au moins quatre cinquièmes de ce qui est chanté,
  sinon tous les demi-tons : une fausse note reste alors fausse, sur son demi-ton le plus proche), puis Épure (bruit, respirations,
  sifflantes, plosives, bruits de bouche), puis Relief, puis l'égaliseur.
- **Basse, guitares, claviers** : Relief, seulement si le niveau de la piste varie beaucoup (6 dB
  pour une basse, 10 dB pour les autres, entre ce qu'il dépasse neuf dixièmes et un dixième du
  temps).
- **Batterie** : aucun plugin. Un compresseur réglé à l'aveugle émousserait ses attaques.

Le seuil de Relief est cherché sur le son pour que les moments forts perdent ce qui est demandé,
et ce que le volume perçu y perd est rendu par le gain de sortie, au demi-décibel.

Un **style de voix** choisit le nettoyage, la compression et la couleur (`--voice`), et `--amount`
la dose :

| Style | Épure : bruit, respirations, sifflantes | Relief | Égaliseur |
|---|---|---|---|
| `naturel` | 6, 4, 4 dB | Velours, 2,5:1, 3 dB retirés | rien |
| `moderne` | 12, 9, 8 dB | Net, 4:1, 6 dB retirés | −2 dB à 300 Hz, +2 dB à 4 kHz, +3 dB au-dessus de 10 kHz |
| `vintage` | 6, 6, 6 dB | Vintage, 3:1, 4 dB retirés | +1,5 dB sous 150 Hz, +1,5 dB à 2,5 kHz, −1,5 dB au-dessus de 9 kHz |
| `intime` | 9, 0, 5 dB | Velours, 3:1, 5 dB retirés, creux remontés de 3 dB | −2 dB à 250 Hz, +2,5 dB au-dessus de 12 kHz |
| `parle` | 12, 12, 6 dB | Net, 5:1, 7 dB retirés | −2 dB à 250 Hz, +2 dB à 3 kHz |

**Ces chiffres sont des choix de ma part.** C'est un point de départ comme en propose une
chaîne de voix, pas le résultat de tests d'écoute. Face à une suite
de voix du commerce, il n'y a ni réverbération, ni délai, ni doublage, ni harmonies, ni
saturation : aucun de ces plugins ne le fait, et Régie n'écrit pas l'état de plugins qu'il ne
peut pas faire tourner.

Tessiture ne joue ses corrections que si l'hôte tourne à la fréquence d'échantillonnage du
fichier, et son état contient toute la prise : un projet grossit d'à peu près la taille de chaque
fichier de voix.

## Remixer un projet enregistré

`regie --project morceau.dawproject` prend un projet exporté par l'hôte (dans Bitwig Studio :
File › Export Project…, DAWproject) et le remixe de zéro, au tempo du projet. Dans la fenêtre,
ouvrez ou déposez le fichier `.dawproject`, ou le dossier où il se trouve : le dossier d'un projet
Bitwig convient dès que l'export y est enregistré. Le fichier `.bwproject` de Bitwig, lui, n'est
pas lu, et les enregistrements du sous-dossier `recordings` ne sont pas des pistes à mixer : ce
sont des prises brutes, sans leur place dans le morceau.

- **Les pistes actives qui contiennent du son** sont mises à plat, un fichier chacune depuis le
  début du morceau, et mixées. Leurs appareils, leur fader, leur panoramique et leur automation
  sont remplacés par ce que Régie décide.
- **Les pistes muettes restent muettes**, avec tout ce qu'elles portent.
- **Les pistes de notes** ne s'entendent pas ici et sont laissées telles quelles : faites-en
  d'abord un bounce. Celle dont le bounce joue à côté (une piste nommée `^` suivi de son nom,
  comme Bitwig nomme un bounce) est rendue muette, pour ne pas entendre les deux ensemble.
- **Les appareils du master** sont gardés, éteints.
- Une piste dont l'hôte étire le son, ou le joue en boucle, est laissée telle quelle, et le
  rapport le dit.

Le résultat va dans un nouveau dossier à côté du projet (`morceau mix Régie`), avec les pistes à
plat, les deux fichiers à comparer et le rapport. **Rien n'est écrasé** : ni le projet lu, ni un
résultat déjà là. Bitwig Studio n'exporte pas l'état de ses propres appareils (Sampler, Reverb…),
seulement celui des plugins : sur les pistes laissées telles quelles, ils reviennent avec leurs
réglages par défaut.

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

Il faut un [Rust](https://rustup.rs) récent (il est compilé avec la 1.100 ; la ligne de commande
seule, `--no-default-features`, se compile avec la 1.88), les fichiers de développement d'ALSA, de
X11 et d'OpenGL que demandent les plugins eux-mêmes, et **les sources des cinq plugins dans des
dossiers à côté de celui-ci** (`../tessiture`, `../epure`, `../relief`, `../tole`, `../bobine`) :
Régie fait tourner leur code. Sans eux, compilez avec `--no-default-features --features gui` :
aucun plugin n'est alors lancé ni écrit.

```sh
mkdir plugins && cd plugins
for name in tessiture epure relief tole bobine regie; do
    git clone https://github.com/r3dlight/$name.git
done
cd regie
packaging/install.sh          # `regie` et `regie-gui` dans ~/.cargo/bin, et un lanceur dans le menu
```

Pour que l'hôte les charge depuis le projet, les plugins eux-mêmes s'installent en CLAP, chacun
depuis son dossier (voir son README).

## Développement

```sh
cargo test                    # les tests
cargo run --release -- --demo /tmp/essai && cargo run --release -- /tmp/essai
```

`src/mix.rs` contient les décisions et leurs chiffres ; `src/loudness.rs`, `src/spectrum.rs` et
`src/filters.rs` les mesures ; `src/roles.rs` la lecture des noms ; `src/dawproject.rs` et
`src/zip.rs` le fichier de projet ; `src/report.rs` le rapport dans les deux langues ;
`src/demo.rs` le morceau synthétique.

## Voix tremblante ou fragile

Sur chaque note tenue (0,35 s au moins), Régie lit ce que fait la hauteur autour de son centre,
la dérive lente mise à part, et distingue :

- un **vibrato** régulier de 4 à 7 Hz, jusqu'à un demi-ton de part et d'autre : laissé tel quel ;
- un **chevrotement** (régulier mais plus rapide que 7 Hz), un vibrato **trop large**, ou une
  hauteur qui **flotte** sans période : réduits dans Tessiture, par son réglage « Vibrato » note
  par note. Une note garde toujours au moins 40 % de son mouvement ;
- un **volume** qui tremble de plus de 1 dB sur la note : compté, pas corrigé.

`--steady` (« Stabiliser le tremblement », 50 % par défaut) dit quelle part de cette réduction est
faite. `--warmth` (« Chaleur si fragile », 1,5 dB par défaut, 3 au plus) est le plus que la voix
reçoit à 220 Hz : la dose suit la part de notes tremblantes, rien pour une voix stable, tout à
partir de 40 %. La piste et le rapport disent combien de notes tremblent et ce qui a été fait.
Les seuils sont des choix, pas des normes ; la dérive lente d'une note n'est pas touchée.

## Morceau de référence

Régie peut tenir le mix contre un morceau dont vous aimez le son. Il en mesure quatre choses :
la répartition du son du grave à l'aigu (par tiers d'octave, de 50 Hz à 12,5 kHz), la largeur
stéréo, les nuances (de combien le volume varie au fil du morceau) et la hauteur des crêtes.
Le niveau d'ensemble ne compte pas. Seules ces mesures sont gardées, dans
`~/.local/share/regie/references` ; le son ne l'est jamais. Une référence mesurée une fois sert
pour tous les projets.

Deux façons de la mesurer, dans la fenêtre (onglet « Référence ») comme en ligne de commande :

- **un fichier** que vous possédez (`--reference titre.flac`) ;
- **l'écoute de ce qui joue** (`--listen "Nom du titre"`, bouton « Écouter ce qui joue ») : lancez
  l'écoute, jouez le titre dans votre lecteur de streaming, terminez. Le son est pris à la sortie
  de l'ordinateur par `parec` (PipeWire ou PulseAudio). Coupez la normalisation du volume dans le
  lecteur, et ne laissez rien d'autre jouer pendant ce temps.

La comparaison dit où le mix s'écarte, par zone et au demi-décibel, puis propose de quoi s'en
rapprocher : un filtre par zone (étagère sous 110 Hz, cloches à 250 Hz et 1,4 kHz, étagère
au-dessus de 4,5 kHz), le même sur toutes les pistes, et un suivi du fader plus ou moins ample.
Chaque proposition s'applique ou se refuse (boutons dans la fenêtre, `--tone` en ligne de
commande) ; rien n'est changé sans cela. Une proposition est un pas de 3 dB au plus : le mix est
mesuré à nouveau, et le reste est reproposé. Dans la fenêtre, chaque proposition dit où elle en est : « Proposée », « Application… » pendant que le mix se recalcule, « Dans le mix » (avec l'écart avant et maintenant, et un bouton « Annuler ») ou « Refusée » ; « Tout annuler » retire tout ce qui a été appliqué. La largeur et les crêtes sont dites, sans proposition.
Un écart de moins de 1,5 dB n'est pas signalé. Un mix avant mastering a des crêtes plus hautes
qu'un titre publié : c'est attendu.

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
