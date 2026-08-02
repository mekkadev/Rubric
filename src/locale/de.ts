/* Deutsch. Jeder Schlüssel, den Englisch trägt, und keiner mehr.
 *
 * ---- Wie hier übersetzt wird ----------------------------------------------
 *
 *  - Der Leser wird durchgehend gesiezt. Ein Mac-Programm für Erwachsene
 *    siezt, so wie Apples eigenes Deutsch es tut.
 *  - Zusammengesetzte Wörter werden zusammengeschrieben: Zeilenabstand,
 *    Satzbreite, Kolumnentitel, Inhaltsverzeichnis, Sprechtempo.
 *  - Die Fachwörter sind die des deutschen Satzes: Schriftgrad, Satzbreite,
 *    Zeilenabstand, Blocksatz, Flattersatz, Bundsteg, Kolumnentitel,
 *    Seitenzahl, Kolophon, Probesatz.
 *  - Beschriftungen auf Bedienelementen sind Infinitive oder Substantive,
 *    keine Sätze: „Buch hinzufügen", „Weiterlesen", „Abbrechen", „Schließen".
 *  - Zwei Pluralkategorien, one und other, in derselben Gestalt wie im
 *    Englischen. Alles Gezählte geht durch {count} und kommt für die Sprache
 *    formatiert an; keine Meldung schreibt selbst eine Zahl.
 *  - Deutsch läuft 20–35 % länger als Englisch. Wo die nächstliegende
 *    Übersetzung nicht in die Leiste oder den Chip passt, steht ein kürzeres
 *    wahres deutsches Wort und keine Abkürzung mit Punkt.
 *
 * ---- Wo dieses Katalogblatt eine eigene Entscheidung trifft ----------------
 *
 * 1. Die Papiere und die Farben tragen ihre Pigmentnamen, nicht ihre
 *    Wörterbuchbedeutung: der Bogen „Ink" ist Tiefschwarz und nicht Tinte,
 *    ochre/verdigris/azure sind Ocker, Grünspan und Azurblau, vermilion ist
 *    Zinnober.
 *
 * 2. Die Buchstaben der Auswahlzeile sind die Anfangsbuchstaben der deutschen
 *    Wörter und wandern darum mit ihnen: Markieren m, Anmerkung a,
 *    Kopieren k, Nachschlagen n, Übersetzen ü, Vorlesen v. „Notiz" und
 *    „Nachschlagen" begännen beide mit n, darum heißt die eigene Notiz des
 *    Lesers hier Anmerkung — was sie in einem Buch ohnehin ist.
 *    Übersetzen bekommt ü: die Tastatur, für die dieses Programm geschrieben
 *    ist, hat diese Taste, und der Handler liest ein einzelnes Zeichen.
 *
 * 3. Die Homonyme bleiben getrennt, wie im Englischen vorgesehen, und fallen
 *    im Deutschen tatsächlich auseinander: ui.search ist „Suche" (der Name
 *    eines Feldes), action.search ist „Suchen" (das Wort auf der Schaltfläche);
 *    catalogue.open ist „Öffnen" (der eingetippten Adresse folgen),
 *    pdf.unlock ist „Entsperren" (die gesperrte Datei aufschließen).
 *
 * 4. Der Probesatz und die Schriftmuster zitieren nicht Melville, sondern
 *    deutsche Prosa: den Anfang von Kafkas „Die Verwandlung" (1915,
 *    gemeinfrei). Ein Schriftmuster in einer Sprache, die der Leser nicht
 *    liest, beweist nichts über eine Satzbreite und einen Zeilenabstand.
 *
 * 5. settings.justified heißt hier „Satzart" und nicht „Blocksatz", weil
 *    „Blocksatz" schon eines der beiden Wörter ist, zwischen denen der Schalter
 *    steht; ein Schalter, der so heißt wie seine eine Stellung, ist im
 *    Deutschen nicht zu lesen.
 *
 * 6. duration.hoursMinutes wählt seinen Plural nach den Stunden, weil
 *    lib/i18n.ts das als count übergibt. Für genau eine Minute nach der vollen
 *    Stunde steht deshalb „2 Stunden 1 Minuten" — derselbe Fehler, den das
 *    englische Blatt an derselben Stelle hat und aus demselben Grund. */

import type { Catalogue } from "../lib/i18n";

export const de: Catalogue = {
  /* ---- Das Programm ------------------------------------------------------- */

  "app.name": "Rubric",

  /* ---- Die Leiste: die Orte und die Gänge --------------------------------- */

  "nav.library": "Bibliothek",
  "nav.log": "Lesetagebuch",
  "nav.catalogues": "Kataloge",
  "nav.quotations": "Zitate",
  "nav.find": "Suchen",
  "nav.import": "Importieren",
  "nav.settings": "Einstellungen",

  /* ---- Wörter auf Bedienelementen, wo immer sie stehen -------------------- */

  "action.close": "Schließen",
  "action.remove": "Entfernen",
  "action.keep": "Behalten",
  "action.tryAgain": "Erneut versuchen",
  "action.done": "Fertig",
  "action.stop": "Anhalten",
  "action.pause": "Pause",
  "action.resume": "Fortsetzen",
  "action.search": "Suchen",
  "action.readAloud": "Vorlesen",
  "action.stopReadingAloud": "Vorlesen beenden",
  "action.audiobook": "Hörbuch",
  "action.marks": "Markierungen",
  "action.backToBook": "Zurück zum Buch",
  "action.backToLibrary": "Zurück zur Bibliothek",
  "action.previousPage": "Vorherige Seite",
  "action.nextPage": "Nächste Seite",
  /* Die Paare an einem Stepper. Sie sagen, worum der Leser bittet, nicht wohin
   * die Zahl geht. */
  "action.smaller": "Kleiner",
  "action.larger": "Größer",
  "action.slower": "Langsamer",
  "action.faster": "Schneller",
  "action.narrower": "Schmaler",
  "action.wider": "Breiter",
  "action.tighter": "Enger",
  "action.looser": "Lockerer",
  "action.shorter": "Kürzer",
  "action.longer": "Länger",

  /* ---- Die eigenen Vorgaben der Bedienelemente (components/ui.tsx) -------- */

  "ui.working": "Arbeitet",
  "ui.clear": "Löschen",
  /** Der Name eines Suchfeldes, nicht das Wort auf der Schaltfläche, die eine
   * Suche ausführt — das ist `action.search`. Im Deutschen fallen die beiden
   * auseinander: das Feld heißt Suche, die Schaltfläche Suchen. */
  "ui.search": "Suche",
  "ui.less": "Weniger",
  "ui.more": "Mehr",
  /** Ein Schalter, vorgelesen: sein Name, dann das Wort, das er zeigt. */
  "ui.toggleName": "{label}, {word}",
  /** Die Bedienelemente eines Steppers, vorgelesen: was sie tun, dann was sie
   * einstellen. */
  "ui.stepperName": "{action}, {label}",
  /** Die Zahl eines Steppers, vorgelesen, wo der Aufrufer nichts Besseres
   * anbietet. */
  "ui.figureUnit": "{figure} {unit}",

  /* ---- Dauern, wie ein Mensch sie ausspricht ------------------------------ */

  "duration.hoursMinutes": {
    one: "{hours} Stunde {minutes} Minuten",
    other: "{hours} Stunden {minutes} Minuten",
  },
  "duration.hours": { one: "{hours} Stunde", other: "{hours} Stunden" },
  "duration.minutes": { one: "{minutes} Minute", other: "{minutes} Minuten" },
  "duration.seconds": { one: "{seconds} Sekunde", other: "{seconds} Sekunden" },
  /** Eine Schätzung, keine Messung. */
  "duration.about": "etwa {duration}",
  "duration.lessThanAMinute": "weniger als eine Minute",
  "duration.underAMinute": "unter einer Minute",

  /* ---- Einheiten ---------------------------------------------------------- */

  "unit.px": "px",
  "unit.pixels": { one: "{count} Pixel", other: "{count} Pixel" },
  "unit.characters": { one: "{count} Zeichen", other: "{count} Zeichen" },
  "unit.milliseconds": {
    one: "{count} Millisekunde",
    other: "{count} Millisekunden",
  },
  "unit.timesTheSize": "{times}-facher Schriftgrad",
  "unit.wordsAMinute": {
    one: "{count} Wort pro Minute",
    other: "{count} Wörter pro Minute",
  },
  "unit.bytes": { one: "{count} Byte", other: "{count} Byte" },
  "unit.kilobytes": "{size} kB",
  "unit.megabytes": "{size} MB",
  "unit.gigabytes": "{size} GB",
  /** US-Dollar, in denen jeder Vorlesedienst seinen Preis veröffentlicht.
   * Deutsch stellt das Zeichen hinter die Zahl. */
  "unit.dollars": "{amount} $",

  /* ---- Das Zeichen für einen weiteren Abschnitt --------------------------- */

  "mark.section": "§",

  /* ---- Was über ein Buch gesagt wird -------------------------------------- */

  "book.chapterNumber": "Kapitel {number}",
  "book.words": { one: "{count} Wort", other: "{count} Wörter" },
  "book.chapters": { one: "{count} Kapitel", other: "{count} Kapitel" },
  "book.finished": "ausgelesen",
  "book.percentIn": "{percent} gelesen",
  "book.noStoredFile": "Zu diesem Buch ist keine Datei gespeichert.",

  /* ---- Formate, wie das Verzeichnis und der Katalog sie setzen ------------ */

  /* Die Kürzel sind Namen und bleiben klein, wie im Englischen; die drei
   * wirklichen Substantive stehen deutsch und groß. */
  "format.epub": "epub",
  "format.fb2": "fb2",
  "format.mobi": "mobi",
  "format.azw3": "azw3",
  "format.pdf": "pdf",
  "format.txt": "Text",
  "format.html": "html",
  "format.markdown": "markdown",
  "format.cbz": "Comic",
  "format.unknown": "Datei",

  /* ---- Die Papiere -------------------------------------------------------- */

  "stock.auto": "Automatisch",
  "stock.auto.note": "folgt dem System",
  "stock.paper": "Papier",
  "stock.paper.note": "warmes Weiß",
  "stock.linen": "Leinen",
  "stock.linen.note": "wärmer, weicher",
  "stock.newsprint": "Zeitungspapier",
  "stock.newsprint.note": "kühles Grau",
  "stock.sepia": "Sepia",
  "stock.sepia.note": "gealtert, blendarm",
  "stock.dusk": "Dämmerung",
  "stock.dusk.note": "für den späten Nachmittag",
  "stock.slate": "Schiefer",
  "stock.slate.note": "dunkel, kühl",
  "stock.night": "Nacht",
  "stock.night.note": "dunkel, warm",
  /* Kein Bogen heißt auf Deutsch Tinte. Der schwärzeste Grund heißt nach dem,
   * was er ist. */
  "stock.ink": "Tiefschwarz",
  "stock.ink.note": "schwarz, höchster Kontrast",

  /* ---- Die Leseschriften -------------------------------------------------- */

  "face.literata": "Literata",
  "face.literata.note": "für Bildschirme gezeichnet",
  "face.garamond": "EB Garamond",
  "face.garamond.note": "Renaissance-Antiqua, ruhig",
  "face.vollkorn": "Vollkorn",
  "face.vollkorn.note": "kräftiger, wärmer",

  /* ---- Die vier Farben des Lesers ----------------------------------------- */

  "ink.rubric": "Zinnober",
  "ink.ochre": "Ocker",
  "ink.verdigris": "Grünspan",
  "ink.azure": "Azurblau",

  /* ---- Die Sprachen, die die Oberfläche spricht --------------------------- */

  "lang.en": "Englisch",
  "lang.de": "Deutsch",
  "lang.ru": "Russisch",

  /* ---- Die Bibliothek ----------------------------------------------------- */

  "library.head": "die Bibliothek",
  "library.list": "Die Bibliothek",
  "library.arriving": "Wird hinzugefügt",
  "library.count": { one: "{count} Buch", other: "{count} Bücher" },
  "library.countOf": {
    one: "{shown} von {count} Buch",
    other: "{shown} von {count} Büchern",
  },
  "library.shownAs": "Ansicht der Bibliothek",
  "library.way.shelves": "Regale",
  "library.way.index": "Verzeichnis",
  "library.empty": "Noch nichts hier. Ziehen Sie ein EPUB irgendwohin auf diese Seite.",
  "library.noMatch": "Kein Buch hier passt zu {query}.",
  "library.addBook": "Buch hinzufügen",
  "library.filter": "Liste nach Titel oder Autor eingrenzen",
  "library.order": "Sortiert nach",
  "library.order.added": "zuletzt hinzugefügt",
  "library.order.read": "zuletzt gelesen",
  "library.order.author": "Autor",
  "library.order.title": "Titel",
  "library.noAuthor": "kein Autor genannt",
  "library.chosen": {
    one: "{count} Buch ausgewählt",
    other: "{count} Bücher ausgewählt",
  },
  "library.chooseNone": "Auswahl aufheben",
  "library.hint":
    "Klicken Sie ein Buch an, um es zu lesen. Mit der Befehlstaste wählen Sie mehrere, mit der Umschalttaste eine Reihe; gemeinsam lassen sie sich entfernen.",
  "library.nothingMarked": "Es wurde noch kein Buch geöffnet, darum ist nichts markiert.",

  /* Die Frage vor dem Entfernen, die nennt, was geht. Drei ganze Sätze, weil
   * die Reihe der Titel in drei Sprachen nicht dieselbe Gestalt hat. */
  "library.remove.one":
    "{first} aus der Bibliothek entfernen? Die Markierungen und die gemerkte Stelle darin gehen mit.",
  "library.remove.two":
    "{first} und {second} aus der Bibliothek entfernen? Die Markierungen und die gemerkten Stellen darin gehen mit.",
  "library.remove.many": {
    one: "{first}, {second} und {count} weiteres Buch aus der Bibliothek entfernen? Die Markierungen und die gemerkten Stellen darin gehen mit.",
    other:
      "{first}, {second} und {count} weitere Bücher aus der Bibliothek entfernen? Die Markierungen und die gemerkten Stellen darin gehen mit.",
  },

  /* ---- Die Regale --------------------------------------------------------- */

  "library.shelf.readingNow": "In Lektüre",
  "library.shelf.recentlyAdded": "Zuletzt hinzugefügt",
  "library.shelf.neverOpened": "Nie geöffnet",

  /* ---- Wozu ein Buch vorgelesen wurde, in seiner Zeile -------------------- */

  "library.narration.ready": "{duration} vorgelesen",
  "library.narration.rendering": "wird vorgelesen, Kapitel {chapter} von {total}",
  "library.narration.queued": "wartet auf das Vorlesen",
  "library.narration.failed": "das Vorlesen wurde abgebrochen",

  /* ---- Der Held der Seite ------------------------------------------------- */

  "hero.label": "Das Buch in der Hand",
  "hero.inHand": "in der Hand",
  "hero.next": "als Nächstes",
  "hero.continue": "Weiterlesen",
  "hero.start": "Lesen beginnen",
  "hero.dots": "Angefangene Bücher",

  /* ---- Eine Zeile des Verzeichnisses -------------------------------------- */

  "entry.dismiss": "Von der Liste nehmen",
  "entry.audiobookOf": "Hörbuch von {title}",
  "entry.chosen": "ausgewählt",

  /* ---- Ein Buch hereinholen ----------------------------------------------- */

  "import.address": "Adresse eines Buches",
  "import.addressPlaceholder": "Adresse einfügen",
  "import.add": "Buch hinzufügen",
  "import.chooseFile": "Datei auswählen",
  "import.idle": "oder ziehen Sie eine Datei irgendwohin auf diese Seite",
  "import.release": "loslassen zum Hinzufügen",
  "import.panelOpen": "das Dateifenster ist offen",
  "import.readingFile": "die Datei wird gelesen",
  "fetch.working": "wird geladen",
  "fetch.fromHost": "wird von {host} geladen",

  /* ---- Was die Maschine sagte, als sie es nicht selbst sagen wollte ------- */

  "error.unknown": "das hat nicht geklappt",

  /* ---- Die Leseseite ------------------------------------------------------ */

  "reader.chapterFailed": "Das Kapitel ließ sich nicht öffnen.",
  "reader.pageOf": "{page} von {pages}",
  "reader.minutesLeft": {
    one: "noch etwa eine Minute in diesem Kapitel",
    other: "noch etwa {count} Minuten in diesem Kapitel",
  },
  "reader.underAMinuteLeft": "weniger als eine Minute in diesem Kapitel",

  /* ---- Das Inhaltsverzeichnis, am vorderen Rand --------------------------- */

  "contents.name": "Inhaltsverzeichnis",
  "contents.none": "Dieses Buch nennt keine Kapitel.",
  "contents.placesKept": "Gemerkte Stellen",

  /* ---- Das Bändchen am Kopf der Seite ------------------------------------- */

  "ribbon.keep": "Diese Seite merken",
  "ribbon.remove": "Lesezeichen entfernen",

  /* ---- Der Streifen am Fuß der Seite -------------------------------------- */

  "furniture.label": "Der Fuß der Seite",
  "furniture.hint":
    "Blättern Sie, indem Sie den äußeren Rand anklicken, oder mit den Pfeiltasten. Befehl-K findet ein Kapitel, eine Stelle oder ein anderes Buch.",
  "furniture.contents.standing": "sichtbar",

  /* ---- Was die Stelle in der Hand anbietet -------------------------------- */

  "selection.label": "Die gewählte Stelle",
  "selection.markIn": "Markieren in",
  "selection.mark": "Markieren",
  "selection.note": "Anmerkung",
  "selection.copy": "Kopieren",
  "selection.lookUp": "Nachschlagen",
  "selection.translate": "Übersetzen",
  /* Der Buchstabe, der jedes Wort ausführt. Es ist der Anfangsbuchstabe des
   * Wortes selbst und wandert darum mit der Übersetzung, sonst passt die
   * Tastatur nicht mehr zu dem, was auf dem Bildschirm steht. */
  "selection.mark.key": "m",
  "selection.note.key": "a",
  "selection.copy.key": "k",
  "selection.lookUp.key": "n",
  "selection.translate.key": "ü",
  "selection.readAloud.key": "v",

  /* ---- Die lebende Stimme ------------------------------------------------- */

  "speech.label": "Vorlesen",
  "speech.pace": "Tempo",

  /* ---- Ein vertontes Buch, dem zugehört wird ------------------------------ */

  "listening.label": "Zuhören",
  "listening.back": "Zurück",
  "listening.forward": "Vor",
  "listening.speed": "Tempo",
  "listening.speedSpoken": "{rate}-faches Tempo der Stimme",
  "listening.follow": "Mitlesen",
  "listening.sleep": "Einschlafen",
  "listening.sleepIn": "Einschlafen in",
  "listening.sleepMinutes": { one: "{count} Minute", other: "{count} Minuten" },
  "listening.sleepSet": {
    one: "Einschlafen in {count} Minute",
    other: "Einschlafen in {count} Minuten",
  },
  "listening.notAtAll": "Gar nicht",

  /* ---- Die Markierungen eines Buches, als Blatt von Auszügen -------------- */

  "quotations.title": "Zitate",
  "quotations.count": { one: "{count} Auszug", other: "{count} Auszüge" },
  "quotations.empty":
    "In diesem Buch ist noch nichts markiert. Wählen Sie beim Lesen eine Stelle aus, und sie wird hier aufbewahrt.",
  "quotations.open": "Die Stelle in {where} öffnen",
  "quotations.removeIn": "Die Stelle in {where} entfernen",
  "quotations.removeIt": "Entfernen",
  "quotations.keepIt": "Behalten",

  /* ---- Das Blatt, das Übersetzen aufschlägt ------------------------------- */

  "translation.into": "Auf {language}",
  "translation.asking": "Die Stelle wird auf {language} angefordert.",
  "translation.byService": "Von {service}.",
  "translation.fromByService": "Aus {language}, von {service}.",
  "translation.keyLocation":
    "Ein Schlüssel für einen Übersetzungsdienst wird bei der Bibliothek aufbewahrt, als translate_key.",
  "translation.nothing": "Der Dienst hat nichts geantwortet.",
  "translation.refused": "Die Stelle wurde nicht übersetzt.",

  /* ---- Die Befehlszeile --------------------------------------------------- */

  "palette.find": "Kapitel, Stelle oder Buch finden",
  "palette.findChapter": "Kapitel finden",
  "palette.matches": "Treffer",
  "palette.kind.chapter": "Kapitel",
  "palette.kind.placeKept": "eine gemerkte Stelle",
  /* Drei der Wörter, auf die die Befehlszeile hört, sind die Überschriften der
   * Seiten, zu denen sie führen, und tragen deren Schlüssel: `settings.title`,
   * `catalogue.title`, `quotations.title`. Nur die drei anderen stehen hier. */
  "palette.command.log": "das Lesetagebuch",
  "palette.command.colophon": "das Kolophon",
  "palette.command.index": "das Verzeichnis",
  "palette.stock": "Papiersorte",
  "palette.stockInUse": "Papiersorte, in Gebrauch",

  /* ---- Das Kolophon ------------------------------------------------------- */

  "colophon.title": "Kolophon",
  "colophon.setting.ragged":
    "Gesetzt aus {face}, {size} Punkt auf {leading}, Satzbreite {measure} Zeichen, Flattersatz, auf {stock}.",
  "colophon.setting.justified":
    "Gesetzt aus {face}, {size} Punkt auf {leading}, Satzbreite {measure} Zeichen, Blocksatz, auf {stock}.",
  "colophon.copy": {
    one: "Dieses Exemplar ist {format} aus {source}. Es umfasst {count} Kapitel, rund {words} Wörter, {reading} Lesezeit.",
    other:
      "Dieses Exemplar ist {format} aus {source}. Es umfasst {count} Kapitel, rund {words} Wörter, {reading} Lesezeit.",
  },
  "colophon.noBook":
    "Es ist kein Buch geöffnet. Der oben genannte Satz gilt für jedes Buch in der Bibliothek.",
  "colophon.changed":
    "Schrift, Schriftgrad, Satzbreite und Papier ändern Sie in den Einstellungen.",
  /* Das Format, in einem Satz genannt, mit dem Artikel, den dieser Satz will. */
  "colophon.format.epub": "ein EPUB",
  "colophon.format.fb2": "ein FB2",
  "colophon.format.mobi": "ein MOBI",
  "colophon.format.azw3": "ein AZW3",
  "colophon.format.pdf": "ein PDF",
  "colophon.format.txt": "eine reine Textdatei",
  "colophon.format.html": "eine HTML-Datei",
  "colophon.format.markdown": "eine Markdown-Datei",
  "colophon.format.cbz": "ein Comic-Archiv",
  "colophon.format.unknown": "eine Datei unbekannten Formats",

  /* ---- Das Lesetagebuch --------------------------------------------------- */

  "log.title": "Lesetagebuch",
  "log.failed": "Das Tagebuch ließ sich nicht lesen.",
  "log.none":
    "Noch nichts aufgezeichnet. Gezählt wird, solange ein Buch geöffnet ist.",
  "log.since": "seit {when}",
  /* "insgesamt" steht hier nicht als Füllwort, sondern als Trennung: {since}
   * endet mit einer Jahreszahl und {duration} beginnt mit einer Zahl, und
   * "seit August 2025 21 Stunden" stellt zwei Zahlen unmittelbar nebeneinander,
   * die nichts miteinander zu tun haben. Ein Wort dazwischen liest sich als
   * Satz statt als Zahlenkette. */
  "log.total": {
    one: "Sie haben {since} insgesamt {duration} gelesen, in einem einzigen Buch.",
    other: "Sie haben {since} insgesamt {duration} gelesen, in {count} Büchern.",
  },
  "log.totalOnly": "Sie haben {since} insgesamt {duration} gelesen.",
  "log.finished": {
    one: "Eines davon haben Sie ausgelesen.",
    other: "{count} davon haben Sie ausgelesen.",
  },
  "log.finishedNone.one": "Sie haben es noch nicht ausgelesen.",
  "log.finishedNone.many": "Sie haben noch keines davon ausgelesen.",
  "log.streak": {
    one: "Die längste ununterbrochene Folge ist {count} Tag.",
    other: "Die längste ununterbrochene Folge ist {count} Tage.",
  },
  "log.today": "Heute haben Sie {duration} gelesen.",
  "log.todayNone": "Heute noch nichts gelesen.",
  "log.caption.weeks": "Jede Zeile ist eine Woche, Montag bis Sonntag.",
  "log.caption.longest":
    "Der längste Tag hier ist {duration} und füllt die ganze Breite seiner Spalte.",
  "log.caption.today": "Heute ist die rote Linie.",
  "log.caption.capped": {
    one: "Gezeichnet ist nur die letzte {count} Woche; der Satz oben zählt jede.",
    other: "Gezeichnet sind nur die letzten {count} Wochen; der Satz oben zählt jede.",
  },
  "log.column.week": "Woche",
  "log.column.minutes": "Minuten",
  "log.todayWord": "Heute",
  "log.cell": "{when}, {duration}",
  "log.cellNone": "{when}, nichts gelesen",

  /* ---- Kataloge ----------------------------------------------------------- */

  "catalogue.title": "Kataloge",
  "catalogue.aCatalogue": "ein Katalog",
  "catalogue.landed": "in der Bibliothek",
  "catalogue.address": "Adresse eines Katalogs",
  "catalogue.addressPlaceholder": "Katalogadresse einfügen",
  "catalogue.searchIn": "{catalogue} durchsuchen",
  "catalogue.searchAgain": "Erneut suchen",
  "catalogue.searchFor": "Nach {query} suchen",
  "catalogue.hintAddress": "Geben Sie eine Adresse ein und drücken Sie die Eingabetaste.",
  "catalogue.hintWord": "Geben Sie ein Wort ein und drücken Sie die Eingabetaste.",
  /** Folgt der Adresse, die in das Feld daneben getippt wurde. */
  "catalogue.open": "Öffnen",
  "catalogue.empty": "Hier ist nichts.",
  "catalogue.nextPage": "Die nächste Seite",
  "catalogue.fetchingNextPage": "Die nächste Seite wird geladen",
  "catalogue.backToCatalogues": "Zurück zu den Katalogen",
  "catalogue.backTo": "Zurück zu {where}",
  "catalogue.known.standardEbooks": "Standard Ebooks",
  "catalogue.known.standardEbooks.note":
    "Gemeinfreie Bücher, neu gesetzt und Korrektur gelesen.",
  "catalogue.known.gutenberg": "Project Gutenberg",
  "catalogue.known.gutenberg.note":
    "Das gemeinfreie Archiv, seit 1971 gescannt und abgeschrieben.",
  "catalogue.calibre": "Ein Calibre-Server",
  "catalogue.calibre.note": "seine Adresse endet auf /opds — oben einfügen",

  /* ---- Das Blatt der Einstellungen ---------------------------------------- */

  "settings.title": "Einstellungen",
  "settings.groups": "Gruppen von Einstellungen",
  "settings.foot":
    "Jede Einstellung hier gilt für jedes Buch in der Bibliothek und wird mit ihr aufbewahrt.",

  /* Der erste Chip heißt „Papier" und ist dasselbe Wort wie das Papier namens
   * Papier, darum trägt er `stock.paper`. Das Feld, das er aufschlägt, heißt
   * `settings.paperStock`. */
  "settings.tab.type": "Schrift",
  "settings.tab.setting": "Satz",
  "settings.tab.reading": "Lesen",
  "settings.tab.speech": "Sprachausgabe",
  "settings.paperStock": "Papiersorte",
  "settings.howSet": "Wie der Text gesetzt ist",

  /* Papier */
  "settings.paper.automatic": "folgt dem System, gerade also {stock}",

  /* Schrift */
  "settings.readingFace": "Leseschrift",
  "settings.size": "Schriftgrad",
  "settings.size.note": "der Grad, in dem der Fließtext gesetzt ist",
  "settings.measure": "Satzbreite",
  "settings.measure.note": "wie breit die Textspalte läuft",
  "settings.leading": "Zeilenabstand",
  "settings.leading.note":
    "der Abstand zwischen den Zeilen, als Vielfaches des Schriftgrads",
  "settings.paragraphSpace": "Absatzabstand",
  "settings.paragraphSpace.note":
    "ein Buch rückt ein oder es setzt Abstand; niemals beides",
  "settings.paragraphSpace.indented": "Eingerückt",
  "settings.paragraphSpace.half": "Halbe Zeile",
  "settings.paragraphSpace.full": "Ganze Zeile",

  /* Wie der Text gesetzt ist */
  "settings.setting.note": "Beides zeigt der Probesatz oben so, wie es gesetzt ist.",
  "settings.justified": "Satzart",
  "settings.justified.note": "beidseitig bündig oder rechts flatternd",
  "settings.justified.ragged": "Flattersatz",
  "settings.justified.flush": "Blocksatz",
  "settings.hyphenated": "Silbentrennung",
  "settings.hyphenated.note": "in der Sprache des Buches, nicht immer Deutsch",
  "settings.hyphenated.whole": "ganze Wörter",
  "settings.hyphenated.broken": "mit Trennstrich",

  /* Lesen */
  "settings.flow": "Textfluss",
  "settings.flow.note": "in Seiten geblättert oder eine durchlaufende Spalte",
  "settings.flow.page": "Seiten",
  "settings.flow.scroll": "Eine Spalte",
  "settings.spread": "Doppelseite",
  "settings.spread.note":
    "zwei Seiten und ein Bundsteg, in einem Fenster, das breit genug dafür ist",
  "settings.spread.one": "eine Seite",
  "settings.spread.two": "zwei Seiten",
  "settings.contents.note": "die Kapitel und ihre Seitenzahlen, am Rand der Seite",
  "settings.contents.away": "eingeklappt",
  "settings.contents.edge": "am Rand",
  "settings.notes": "Anmerkungen",
  "settings.notes.note": "wo Ihre eigenen Markierungen erscheinen",
  "settings.notes.margin": "Der Rand",
  "settings.notes.inline": "Der Text",
  "settings.clickToTurn": "Klicken zum Blättern",
  "settings.clickToTurn.thirds": "die äußeren Drittel",
  "settings.hideChrome": "Kolumnentitel und Seitenzahl ausblenden",
  "settings.hideChrome.reading": "beim Lesen",
  "settings.never": "nie",
  "settings.ink": "Markierfarbe",
  "settings.ink.note":
    "die Farbe, in der eine neue Markierung entsteht; der Probesatz oben zeigt sie",
  "settings.translateTo": "Übersetzen in",
  "settings.translateTo.note":
    "die Sprache, in die eine Stelle gebracht wird, wenn darum gebeten wird",
  "settings.lang": "Sprache der Oberfläche",
  "settings.lang.note":
    "die Sprache, die Rubric selbst spricht, nicht die Sprache eines Buches",
  "settings.lang.system": "Wie das System",

  /* Sprachausgabe */
  "settings.speech.readAlong": "Während Sie mitlesen",
  "settings.speech.rendered": "Ein ganzes Buch, vertont",
  "settings.rate": "Sprechtempo",
  "settings.rate.note": "wie schnell dieser Mac spricht, in Wörtern pro Minute",
  "settings.speakingVoice": "Sprechstimme",
  "settings.speakingVoice.some": "die Stimmen, die dieser Mac für diese Sprachen hat",
  "settings.speakingVoice.none": "dieser Mac nennt keine Stimmen",
  "settings.voice.system": "Die Systemstimme",
  "settings.hearParagraph": "Den Absatz oben hören",
  "settings.readItAloud": "Vorlesen",
  "settings.narrationVoice": "Erzählstimme",
  "settings.narrationVoice.some":
    "die Stimme, in der ein ganzes Buch vertont wird; geholt wird sie im Studio",
  "settings.narrationVoice.none":
    "noch kann keine Stimme ein Buch vertonen; geholt wird eine im Studio",
  "settings.voice.best": "Am besten für das Buch",
  "settings.voice.toFetch": "{voice}, zu laden",
  "settings.footnotes": "Fußnoten",
  "settings.footnotes.note": "was die Anmerkungen des Autors beim Vorlesen bewirken",
  "settings.footnotes.skip": "Ausgelassen",
  "settings.footnotes.after": "Nach dem Absatz",
  "settings.footnotes.inline": "Wo die Ziffer steht",
  "settings.pauseSentence": "Nach einem Satz",
  "settings.pauseSentence.note":
    "der Atem zwischen einem Satz und dem nächsten, in Millisekunden",
  "settings.pauseParagraph": "Nach einem Absatz",
  "settings.pauseParagraph.note": "in Millisekunden",
  "settings.pauseSection": "Nach einem Abschnitt",
  "settings.pauseSection.note":
    "und vor und nach einer Überschrift und bei einem Szenenwechsel",
  "settings.silence.none": "keine",
  "settings.silence.noPause": "keine Pause",

  /* Der Probesatz, wo kein Buch geöffnet ist. Kafka, Die Verwandlung, 1915 —
   * gemeinfrei, und deutsche Prosa, an der sich eine Satzbreite, ein
   * Zeilenabstand und ein Absatzabstand zugleich beurteilen lassen. */
  "settings.proof.opening":
    "Als Gregor Samsa eines Morgens aus unruhigen Träumen erwachte, fand er sich in seinem Bett zu einem ungeheueren Ungeziefer verwandelt. Er lag auf seinem panzerartig harten Rücken und sah, wenn er den Kopf ein wenig hob, ",
  "settings.proof.marked": "seinen gewölbten, braunen Bauch",
  "settings.proof.second":
    "Die Bettdecke, zum gänzlichen Niedergleiten bereit, konnte sich kaum noch auf seiner Höhe erhalten. Seine vielen, im Vergleich zu seinem sonstigen Umfang kläglich dünnen Beine flimmerten ihm hilflos vor den Augen.",
  /* Die drei Zeilen des Musterblocks eines Papiers, jede kurz genug für eine
   * Zeile im Grad des Fließtextes. */
  "settings.specimen.first": "Als Gregor Samsa eines",
  "settings.specimen.second": "Morgens aus unruhigen",
  "settings.specimen.third": "Träumen erwachte, fand",
  /* Eine Zeile Schriftmuster, am Beschnitt abgeschnitten, wie eine Musterzeile
   * es ist. */
  "settings.faceLine.opening": "Als Gregor Samsa eines Morgens aus unruhigen Träumen ",
  "settings.faceLine.marked": "erwachte, fand er sich",
  "settings.faceLine.closing":
    " in seinem Bett zu einem ungeheueren Ungeziefer verwandelt",

  /* ---- Das Studio --------------------------------------------------------- */

  "studio.title": "Studio",
  "studio.missing": "Dieses Buch ist nicht in der Bibliothek.",
  "studio.length": {
    one: "{title} umfasst {words} Wörter in {count} Kapitel.",
    other: "{title} umfasst {words} Wörter in {count} Kapiteln.",
  },
  "studio.noVoiceFor":
    "Noch liest keine Stimme auf diesem Rechner {language}. Jede Stimme, die die Maschine kennt, steht unten, mit dem, was sie jeweils braucht.",
  "studio.thisBooksLanguage": "die Sprache dieses Buches",
  "studio.anotherLanguage": "eine andere Sprache",
  "studio.readBy":
    "Gelesen von {voice}, mit {rate} Wörtern pro Minute — dem eingestellten Sprechtempo — ergibt das etwa {duration} Audio.",
  "studio.estimate":
    "Mit {rate} Wörtern pro Minute — dem eingestellten Sprechtempo — ergibt das etwa {duration} Audio.",
  "studio.voiceStopped":
    "{voice} ist die gewählte Stimme und kann es noch nicht lesen. {reason}",
  "studio.impediment.language": "Liest {languages}. Dieses Buch ist auf {language}.",
  "studio.impediment.fetch": "{size} zu laden, bevor sie lesen kann.",
  "studio.languages.none": "keine Sprache, die sie nennt",
  "studio.languages.and": "{list} und {last}",

  "studio.cost":
    "Etwa {low} bis {high}: {characters} Zeichen zum veröffentlichten Preis von {service} von {rateLow} bis {rateHigh} je Million, in US-Dollar. Es ist eine Schätzung — der Preis stammt vom Dienst und ändert sich, und die Rechnung kommt ebenfalls von dort.",
  "studio.cost.unknownRate":
    "{characters} Zeichen gingen an den Dienst hinter {voice} und würden über Ihren Schlüssel abgerechnet. Diese Seite kennt den Preis dieses Dienstes nicht und rät die Zahl darum nicht.",
  "studio.cost.carried":
    "Bereits vertonte Kapitel werden nicht noch einmal angefragt; das Weitermachen kostet darum weniger als dies.",

  "studio.group.here": "auf diesem Mac",
  "studio.group.toFetch": "erst zu laden",
  "studio.group.keys": "mit eigenem Schlüssel",
  "studio.group.rendering": "die Vertonung",
  "studio.group.waysOut": "zwei Wege hinaus",
  "studio.here.none": "Dieser Rechner bietet keine eigene Stimme.",
  "studio.toFetch.none": "Nichts wartet darauf, geladen zu werden.",
  "studio.fetch": "Laden",
  "studio.fetching": "Wird geladen",

  "studio.key.held": "Für diesen Dienst ist ein Schlüssel hinterlegt.",
  "studio.key.none": "Noch kein Schlüssel.",
  "studio.key.field": "Schlüssel für {service}",
  "studio.key.paste": "Schlüssel einfügen",
  "studio.key.replace": "zum Ersetzen einen anderen Schlüssel einfügen",
  "studio.key.hint":
    "Wird bei der Bibliothek aufbewahrt und nirgendwohin geschickt außer an den Dienst, zu dem er gehört.",
  "studio.key.keep": "Schlüssel behalten",
  "studio.service.noVoices":
    "Von {service} kam keine Stimme zurück. Der Schlüssel gehört vielleicht zu einem anderen Produkt, oder der Dienst ist nicht erreichbar.",
  "studio.service.appearWithKey":
    "Stimmen von {service} erscheinen hier, sobald ein Schlüssel hinterlegt ist. Bis dahin wird nichts verschickt.",
  "studio.service.billed": "{service}, über Ihren Schlüssel abgerechnet",
  "studio.service.azure.aside":
    "Azure verlangt neben dem Schlüssel eine Region. Schreiben Sie sie mit einem Doppelpunkt dazwischen vor den Schlüssel, so wie die Portalseite es druckt.",
  "studio.service.azure.malformed":
    "Das ist ein Schlüssel für sich allein. Azure verlangt die Region davor, mit einem Doppelpunkt dazwischen.",

  "studio.progress.rendering": "Kapitel {chapter} von {total}. Bisher {duration} Audio.",
  "studio.progress.queued":
    "Angehalten nach Kapitel {chapter} von {total}, {duration} Audio sind aufbewahrt. Das Weitermachen setzt dort an, wo es aufhörte.",
  "studio.progress.ready": {
    one: "Ganz vertont: {count} Kapitel, {duration} Audio.",
    other: "Ganz vertont: {count} Kapitel, {duration} Audio.",
  },
  "studio.progress.failed": "Die Vertonung brach vor dem Ende des Buches ab.",
  "studio.progress.none": "Noch nichts vertont.",
  "studio.renderedBy": "Gelesen von {voice}.",

  "studio.begin": "Vertonung beginnen",
  "studio.carryOn": "Weitermachen",
  "studio.stopRendering": "Vertonung anhalten",
  "studio.discard": "Audio verwerfen",
  "studio.discard.frees":
    "Das Verwerfen gibt etwa {size} frei und lässt das Buch selbst unberührt.",
  "studio.chooseUsableVoice":
    "Wählen Sie eine Stimme, die dieses Buch lesen kann, oder erfüllen Sie, was die obige braucht, dann kann die Vertonung beginnen.",
  "studio.noVoiceToRender": "Es gibt noch keine Stimme zum Vertonen.",

  "studio.m4b": "Eine M4B",
  "studio.m4b.note":
    "eine Datei mit Kapitelmarken und dem Cover darin, für andere Abspieler",
  "studio.folder": "Ein Ordner voller Kapitel",
  "studio.folder.note":
    "eine Datei je Kapitel, unkomprimiert, mit dem Cover und einer Wiedergabeliste daneben",
  "studio.write": "Schreiben",
  "studio.writing": "Wird geschrieben",
  "studio.written": "Geschrieben nach {where}.",

  /* ---- Ein Buch mit festem Satz: die PDF-Oberfläche ----------------------- */

  "pdf.opening": "Die Datei wird geöffnet.",
  "pdf.failed": "Die Datei ließ sich nicht öffnen.",
  "pdf.password": "Passwort",
  "pdf.locked": "Diese Datei ist gesperrt.",
  "pdf.wrongPassword": "Mit diesem Passwort ließ sie sich nicht öffnen.",
  /** Entsperrt die Datei, zu der das Feld darüber gehört. */
  "pdf.unlock": "Entsperren",
  "pdf.fitWidth": "Breite anpassen",
  "pdf.pageFailed": "Seite {page} ließ sich nicht zeichnen.",

  /* ---- Ein Buch mit festem Satz: die Comic-Oberfläche --------------------- */

  "comic.opening": "Das Archiv wird geöffnet.",
  "comic.failed": "Das Archiv ließ sich nicht öffnen.",
  "comic.empty": "Dieses Archiv enthält keine Seiten.",
  "comic.pageAlt": "Seite {page}",
  "comic.pageFailed": "Seite {page} ließ sich nicht entpacken.",
  "comic.unpacking": "Seite {page} wird entpackt.",
  "comic.lastPage": "die letzte Seite",
  "comic.lastPages": "die letzten Seiten",
  "comic.pagesLeft": { one: "noch {count} Seite", other: "noch {count} Seiten" },

  /* ---- Die Seite, auf der ein fest gesetztes Buch aufgeschlagen ist ------- */

  "page.number": "Seitenzahl",
  "page.ofTotal": "Seite {page} von {pages}",
  /* Die zwei Hälften derselben Zeile, weil das Feld, in das der Leser eine
   * Seitenzahl tippt, zwischen ihnen steht. Sonst ist nichts im Programm so
   * gesetzt. */
  "page.before": "Seite",
  "page.after": "von {pages}",
};

export default de;
