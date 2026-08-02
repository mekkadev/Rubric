/* English. The catalogue every other language is measured against.
 *
 * ---- How a key is named ---------------------------------------------------
 *
 * Dotted, and named for where the string lives and what it says:
 * `library.empty`, `reader.minutesLeft`, `studio.estimate`,
 * `settings.paper.automatic`. The first part is the surface, the rest is the
 * thing. A string that appears on two surfaces in the same sense gets one key
 * and lives under the vocabulary it belongs to — `action.*` for the words on
 * controls, `book.*` for the things said about a book, `format.*`, `stock.*`,
 * `face.*`, `ink.*`, `unit.*`, `duration.*`.
 *
 * The one exception to "one string, one key" is a word that is the same in
 * English and will not be the same elsewhere. "Open it" opens a catalogue in
 * one place and unlocks a PDF in another; "Search" is a button in one place and
 * the name of a field in another. Those are separate keys, because a language
 * that inflects the verb by its object cannot serve both from one string.
 *
 * ---- Plurals --------------------------------------------------------------
 *
 * Anything counted is an object with the CLDR categories and goes through
 * `count`, even here where English only ever uses `one` and `other`. Russian
 * needs `one`, `few`, `many` and `other`, and the shape has to match or the
 * catalogues cannot be compared. `{count}` is available to the template and
 * arrives already formatted for the locale.
 *
 * ---- Figures --------------------------------------------------------------
 *
 * No message writes a number, a date, a percentage or a duration itself. They
 * arrive as parameters, formatted by the helpers in lib/i18n.ts — `number`,
 * `approximate`, `percent`, `date`, `month`, `duration` — and a sentence that
 * would paste `${n}` into itself is a sentence that is wrong in every language
 * but the one it was written in.
 *
 * Nothing here is assembled from fragments. Where a sentence has two shapes —
 * justified or ragged, one book or several — both shapes are whole keys. */

import type { Catalogue } from "../lib/i18n";

export const en: Catalogue = {
  /* ---- The application ---------------------------------------------------- */

  "app.name": "Rubric",

  /* ---- The rail: the places, and the errands ------------------------------ */

  "nav.library": "Library",
  "nav.log": "Reading log",
  "nav.catalogues": "Catalogues",
  "nav.quotations": "Quotations",
  "nav.find": "Find",
  "nav.import": "Import",
  "nav.settings": "Settings",

  /* ---- Words on controls, wherever they stand ----------------------------- */

  "action.close": "Close",
  "action.remove": "Remove",
  "action.keep": "Keep",
  "action.tryAgain": "Try again",
  "action.done": "Done",
  "action.stop": "Stop",
  "action.pause": "Pause",
  "action.resume": "Resume",
  "action.search": "Search",
  "action.readAloud": "Read aloud",
  "action.stopReadingAloud": "Stop reading aloud",
  "action.audiobook": "Audiobook",
  "action.marks": "Marks",
  "action.backToBook": "Back to the book",
  "action.backToLibrary": "Back to the library",
  "action.previousPage": "Previous page",
  "action.nextPage": "Next page",
  /* The pairs on a Stepper. Say what the reader is asking for, not which way
   * the number goes. */
  "action.smaller": "Smaller",
  "action.larger": "Larger",
  "action.slower": "Slower",
  "action.faster": "Faster",
  "action.narrower": "Narrower",
  "action.wider": "Wider",
  "action.tighter": "Tighter",
  "action.looser": "Looser",
  "action.shorter": "Shorter",
  "action.longer": "Longer",

  /* ---- The control vocabulary's own defaults (components/ui.tsx) ---------- */

  "ui.working": "Working",
  "ui.clear": "Clear",
  /** The name of a search field, not the word on a button that runs one —
   * `action.search` is that. English spells them alike; most languages do not. */
  "ui.search": "Search",
  "ui.less": "Less",
  "ui.more": "More",
  /** A toggle read out: its name, then the word it is showing. */
  "ui.toggleName": "{label}, {word}",
  /** A stepper's own controls read out: what it does, then what it sets. */
  "ui.stepperName": "{action}, {label}",
  /** A stepper's figure read out, where the caller offers nothing better. */
  "ui.figureUnit": "{figure} {unit}",

  /* ---- Durations, as a person says them out loud -------------------------- */

  "duration.hoursMinutes": {
    one: "{hours} hour {minutes} minutes",
    other: "{hours} hours {minutes} minutes",
  },
  "duration.hours": { one: "{hours} hour", other: "{hours} hours" },
  "duration.minutes": { one: "{minutes} minute", other: "{minutes} minutes" },
  "duration.seconds": { one: "{seconds} second", other: "{seconds} seconds" },
  /** An estimate rather than a measurement. */
  "duration.about": "about {duration}",
  "duration.lessThanAMinute": "less than a minute",
  "duration.underAMinute": "under a minute",

  /* ---- Units -------------------------------------------------------------- */

  "unit.px": "px",
  "unit.pixels": { one: "{count} pixel", other: "{count} pixels" },
  "unit.characters": { one: "{count} character", other: "{count} characters" },
  "unit.milliseconds": { one: "{count} millisecond", other: "{count} milliseconds" },
  "unit.timesTheSize": "{times} times the size",
  "unit.wordsAMinute": { one: "{count} word a minute", other: "{count} words a minute" },
  "unit.bytes": { one: "{count} byte", other: "{count} bytes" },
  "unit.kilobytes": "{size} kB",
  "unit.megabytes": "{size} MB",
  "unit.gigabytes": "{size} GB",
  /** US dollars, which is what every narration service publishes its rate in. */
  "unit.dollars": "${amount}",

  /* ---- The mark for a further section, where the type has to carry one ---- */

  "mark.section": "§",

  /* ---- What is said about a book ------------------------------------------ */

  "book.chapterNumber": "Chapter {number}",
  "book.words": { one: "{count} word", other: "{count} words" },
  "book.chapters": { one: "{count} chapter", other: "{count} chapters" },
  "book.finished": "finished",
  "book.percentIn": "{percent} in",
  "book.noStoredFile": "This book has no stored file.",

  /* ---- Formats, as the index and the catalogue set them ------------------- */

  "format.epub": "epub",
  "format.fb2": "fb2",
  "format.mobi": "mobi",
  "format.azw3": "azw3",
  "format.pdf": "pdf",
  "format.txt": "text",
  "format.html": "html",
  "format.markdown": "markdown",
  "format.cbz": "comics",
  "format.unknown": "file",

  /* ---- Paper stocks ------------------------------------------------------- */

  "stock.auto": "Automatic",
  "stock.auto.note": "follows the system",
  "stock.paper": "Paper",
  "stock.paper.note": "warm white",
  "stock.linen": "Linen",
  "stock.linen.note": "warmer, softer",
  "stock.newsprint": "Newsprint",
  "stock.newsprint.note": "cool grey",
  "stock.sepia": "Sepia",
  "stock.sepia.note": "aged, low glare",
  "stock.dusk": "Dusk",
  "stock.dusk.note": "for late afternoon",
  "stock.slate": "Slate",
  "stock.slate.note": "dark, cool",
  "stock.night": "Night",
  "stock.night.note": "dark, warm",
  "stock.ink": "Ink",
  "stock.ink.note": "black, highest contrast",

  /* ---- Reading faces ------------------------------------------------------ */

  "face.literata": "Literata",
  "face.literata.note": "drawn for screens",
  "face.garamond": "EB Garamond",
  "face.garamond.note": "old-style, quiet",
  "face.vollkorn": "Vollkorn",
  "face.vollkorn.note": "sturdier, warmer",

  /* ---- The reader's four inks --------------------------------------------- */

  "ink.rubric": "Vermilion",
  "ink.ochre": "Ochre",
  "ink.verdigris": "Verdigris",
  "ink.azure": "Azure",

  /* ---- The languages the interface speaks --------------------------------- */

  "lang.en": "English",
  "lang.de": "German",
  "lang.ru": "Russian",

  /* ---- The library -------------------------------------------------------- */

  "library.head": "the library",
  "library.list": "The library",
  "library.arriving": "Arriving",
  "library.count": { one: "{count} book", other: "{count} books" },
  "library.countOf": {
    one: "{shown} of {count} book",
    other: "{shown} of {count} books",
  },
  "library.shownAs": "The library shown as",
  "library.way.shelves": "shelves",
  "library.way.index": "index",
  "library.empty": "Nothing here yet. Drop an EPUB anywhere on this page.",
  "library.noMatch": "No book here answers to {query}.",
  "library.addBook": "Add a book",
  "library.filter": "Narrow the list by title or author",
  "library.order": "In order of",
  "library.order.added": "recently added",
  "library.order.read": "recently read",
  "library.order.author": "author",
  "library.order.title": "title",
  "library.noAuthor": "no author named",
  "library.chosen": { one: "{count} book chosen", other: "{count} books chosen" },
  "library.chooseNone": "Choose none",
  "library.hint":
    "Click a book to read it. Hold command to choose several, or shift for a run, and they can be removed together.",
  "library.nothingMarked": "No book has been opened yet, so nothing is marked.",

  /* The removal question, naming what will go. Three whole sentences, because
   * the list of titles is not the same shape in three languages. */
  "library.remove.one":
    "Remove {first} from the library? The marks and the place kept in it go too.",
  "library.remove.two":
    "Remove {first} and {second} from the library? The marks and the place kept in them go too.",
  "library.remove.many": {
    one: "Remove {first}, {second} and {count} more from the library? The marks and the place kept in them go too.",
    other:
      "Remove {first}, {second} and {count} more from the library? The marks and the place kept in them go too.",
  },

  /* ---- The shelves -------------------------------------------------------- */

  "library.shelf.readingNow": "Reading now",
  "library.shelf.recentlyAdded": "Recently added",
  "library.shelf.neverOpened": "Never opened",

  /* ---- What a book has been read aloud into, on its row ------------------- */

  "library.narration.ready": "{duration} read aloud",
  "library.narration.rendering": "being read aloud, chapter {chapter} of {total}",
  "library.narration.queued": "waiting to be read aloud",
  "library.narration.failed": "the reading aloud stopped",

  /* ---- The hero ----------------------------------------------------------- */

  "hero.label": "The book in hand",
  "hero.inHand": "in hand",
  "hero.next": "next",
  "hero.continue": "Continue reading",
  "hero.start": "Start reading",
  "hero.dots": "Books in progress",

  /* ---- One line of the index ---------------------------------------------- */

  "entry.dismiss": "Take it off the list",
  "entry.audiobookOf": "Audiobook of {title}",
  "entry.chosen": "chosen",

  /* ---- Getting a book in -------------------------------------------------- */

  "import.address": "Address of a book",
  "import.addressPlaceholder": "Paste an address",
  "import.add": "Add the book",
  "import.chooseFile": "Choose a file",
  "import.idle": "or drop a file anywhere on this page",
  "import.release": "release to add",
  "import.panelOpen": "the file panel is open",
  "import.readingFile": "reading the file",
  "fetch.working": "fetching",
  "fetch.fromHost": "fetching from {host}",

  /* ---- What the engine said when it would not say it itself --------------- */

  "error.unknown": "that did not work",

  /* ---- The reading page --------------------------------------------------- */

  "reader.chapterFailed": "The chapter did not open.",
  "reader.pageOf": "{page} of {pages}",
  "reader.minutesLeft": {
    one: "about a minute left in this chapter",
    other: "about {count} minutes left in this chapter",
  },
  "reader.underAMinuteLeft": "less than a minute left in this chapter",

  /* ---- The contents, standing along the leading edge ---------------------- */

  "contents.name": "Contents",
  "contents.none": "This book names no chapters.",
  "contents.placesKept": "Places kept",

  /* ---- The ribbon at the head of the page --------------------------------- */

  "ribbon.keep": "Keep this page",
  "ribbon.remove": "Remove the bookmark",

  /* ---- The strip at the foot of the page ---------------------------------- */

  "furniture.label": "The foot of the page",
  "furniture.hint":
    "Turn the page by clicking its outer edge, or with the arrow keys. Command-K finds a chapter, a passage or another book.",
  "furniture.contents.standing": "standing",

  /* ---- What the passage in hand offers ------------------------------------ */

  "selection.label": "The passage in hand",
  "selection.markIn": "Mark in",
  "selection.mark": "Mark",
  "selection.note": "Note",
  "selection.copy": "Copy",
  "selection.lookUp": "Look up",
  "selection.translate": "Translate",
  /* The letter that runs each word. It is the word's own initial, so it is
   * translated with the word or the keyboard stops matching what is on screen. */
  "selection.mark.key": "m",
  "selection.note.key": "n",
  "selection.copy.key": "c",
  "selection.lookUp.key": "l",
  "selection.translate.key": "t",
  "selection.readAloud.key": "r",

  /* ---- The live voice ----------------------------------------------------- */

  "speech.label": "Reading aloud",
  "speech.pace": "Pace",

  /* ---- A rendered book, being listened to --------------------------------- */

  "listening.label": "Listening",
  "listening.back": "Back",
  "listening.forward": "Forward",
  "listening.speed": "Speed",
  "listening.speedSpoken": "{rate} times the voice's own pace",
  "listening.follow": "Follow",
  "listening.sleep": "Sleep",
  "listening.sleepIn": "Sleep in",
  "listening.sleepMinutes": { one: "{count} minute", other: "{count} minutes" },
  "listening.sleepSet": {
    one: "Sleep in {count} minute",
    other: "Sleep in {count} minutes",
  },
  "listening.notAtAll": "Not at all",

  /* ---- The marks in a book, as a page of extracts ------------------------- */

  "quotations.title": "quotations",
  "quotations.count": { one: "{count} extract", other: "{count} extracts" },
  "quotations.empty":
    "Nothing marked in this book yet. Select a passage while reading and it will be kept here.",
  "quotations.open": "Open the passage in {where}",
  "quotations.removeIn": "Remove the passage in {where}",
  "quotations.removeIt": "Remove it",
  "quotations.keepIt": "Keep it",

  /* ---- The sheet Translate opens ------------------------------------------ */

  "translation.into": "Into {language}",
  "translation.asking": "Asking for the passage in {language}.",
  "translation.byService": "By {service}.",
  "translation.fromByService": "From {language}, by {service}.",
  "translation.keyLocation":
    "A key for a translation service is kept with the library, as translate_key.",
  "translation.nothing": "The service answered with nothing.",
  "translation.refused": "The passage was not translated.",

  /* ---- The command surface ------------------------------------------------ */

  "palette.find": "Find a chapter, a passage, a book",
  "palette.findChapter": "Find a chapter",
  "palette.matches": "Matches",
  "palette.kind.chapter": "chapter",
  "palette.kind.placeKept": "a place kept",
  /* Three of the words the palette answers to are the headings of the pages
   * they lead to, and take those keys: `settings.title`, `catalogue.title`,
   * `quotations.title`. Only the three that are not stand here. */
  "palette.command.log": "the reading log",
  "palette.command.colophon": "the colophon",
  "palette.command.index": "the index",
  "palette.stock": "paper stock",
  "palette.stockInUse": "paper stock, in use",

  /* ---- The colophon ------------------------------------------------------- */

  "colophon.title": "colophon",
  "colophon.setting.ragged":
    "Set in {face} at {size} point over {leading}, measure {measure} characters, ragged right, on {stock}.",
  "colophon.setting.justified":
    "Set in {face} at {size} point over {leading}, measure {measure} characters, justified, on {stock}.",
  "colophon.copy": {
    one: "This copy is {format} from {source}. It runs to {count} chapter, some {words} words, {reading} of reading.",
    other:
      "This copy is {format} from {source}. It runs to {count} chapters, some {words} words, {reading} of reading.",
  },
  "colophon.noBook":
    "No book is open. The setting stated above holds for every book in the library.",
  "colophon.changed":
    "The face, the size, the measure and the paper are changed in the settings.",
  /* The format named inside a sentence, with the article that sentence wants. */
  "colophon.format.epub": "an EPUB",
  "colophon.format.fb2": "an FB2",
  "colophon.format.mobi": "a MOBI",
  "colophon.format.azw3": "an AZW3",
  "colophon.format.pdf": "a PDF",
  "colophon.format.txt": "a plain text file",
  "colophon.format.html": "an HTML file",
  "colophon.format.markdown": "a Markdown file",
  "colophon.format.cbz": "a comic archive",
  "colophon.format.unknown": "a file of no known format",

  /* ---- The reading log ---------------------------------------------------- */

  "log.title": "reading log",
  "log.failed": "The log could not be read.",
  "log.none": "Nothing recorded yet. Reading is counted while a book is open.",
  "log.since": "since {when}",
  "log.total": {
    one: "You have read for {duration} {since}, in one book.",
    other: "You have read for {duration} {since}, across {count} books.",
  },
  "log.totalOnly": "You have read for {duration} {since}.",
  "log.finished": {
    one: "You have finished one of them.",
    other: "You have finished {count} of them.",
  },
  "log.finishedNone.one": "You have not finished it yet.",
  "log.finishedNone.many": "You have finished none of them yet.",
  "log.streak": {
    one: "The longest unbroken run is {count} day.",
    other: "The longest unbroken run is {count} days.",
  },
  "log.today": "Today you have read for {duration}.",
  "log.todayNone": "Nothing read today yet.",
  "log.caption.weeks": "Each line is a week, Monday to Sunday.",
  "log.caption.longest":
    "The longest day here is {duration}, and runs the full width of its column.",
  "log.caption.today": "Today is the red rule.",
  "log.caption.capped": {
    one: "Only the last {count} week is drawn; the sentence above counts every one.",
    other: "Only the last {count} weeks are drawn; the sentence above counts every one.",
  },
  "log.column.week": "week",
  "log.column.minutes": "minutes",
  "log.todayWord": "Today",
  "log.cell": "{when}, {duration}",
  "log.cellNone": "{when}, no reading",

  /* ---- Catalogues --------------------------------------------------------- */

  /* The heading over the page is set as furniture and the rail's name for the
   * same place is set as a label; where the page needs the place named in
   * sentence case — its own title, the label on the list — it uses
   * `nav.catalogues`. */
  "catalogue.title": "catalogues",
  "catalogue.aCatalogue": "a catalogue",
  "catalogue.landed": "in the library",
  "catalogue.address": "Address of a catalogue",
  "catalogue.addressPlaceholder": "Paste a catalogue address",
  "catalogue.searchIn": "Search {catalogue}",
  "catalogue.searchAgain": "Search again",
  "catalogue.searchFor": "Search for {query}",
  "catalogue.hintAddress": "Type an address and press Return.",
  "catalogue.hintWord": "Type a word and press Return.",
  /** Follows the address that was typed into the field beside it. */
  "catalogue.open": "Open it",
  "catalogue.empty": "Nothing in this one.",
  "catalogue.nextPage": "The next page",
  "catalogue.fetchingNextPage": "Fetching the next page",
  "catalogue.backToCatalogues": "Back to the catalogues",
  "catalogue.backTo": "Back to {where}",
  "catalogue.known.standardEbooks": "Standard Ebooks",
  "catalogue.known.standardEbooks.note":
    "Public-domain books, newly typeset and proofread.",
  "catalogue.known.gutenberg": "Project Gutenberg",
  "catalogue.known.gutenberg.note":
    "The public-domain archive, scanned and transcribed since 1971.",
  "catalogue.calibre": "A Calibre server",
  "catalogue.calibre.note": "its address ends in /opds — paste it above",

  /* ---- The settings sheet ------------------------------------------------- */

  "settings.title": "settings",
  "settings.groups": "Groups of settings",
  "settings.foot":
    "Every setting here holds for every book in the library, and is kept with it.",

  /* The first chip says "Paper" and is the same word as the stock called Paper,
   * so it takes `stock.paper`. The panel it opens is named `settings.paperStock`. */
  "settings.tab.type": "Type",
  "settings.tab.setting": "Setting",
  "settings.tab.reading": "Reading",
  "settings.tab.speech": "Speech",
  "settings.paperStock": "Paper stock",
  "settings.howSet": "How the text is set",

  /* Paper */
  "settings.paper.automatic": "follows the system, which is {stock} just now",

  /* Type */
  "settings.readingFace": "Reading face",
  "settings.size": "Size",
  "settings.size.note": "the size prose is set at",
  "settings.measure": "Measure",
  "settings.measure.note": "how wide the column of text runs",
  "settings.leading": "Leading",
  "settings.leading.note": "the distance between lines, as a multiple of the size",
  "settings.paragraphSpace": "Space between paragraphs",
  "settings.paragraphSpace.note": "a book indents or it spaces; it never does both",
  "settings.paragraphSpace.indented": "Indented",
  "settings.paragraphSpace.half": "Half a line",
  "settings.paragraphSpace.full": "A full line",

  /* How the text is set */
  "settings.setting.note": "Both are shown in the proof above as they are set.",
  "settings.justified": "Justified",
  "settings.justified.note": "flush at both edges, or ragged at the right",
  "settings.justified.ragged": "ragged right",
  "settings.justified.flush": "flush both edges",
  "settings.hyphenated": "Hyphenated",
  "settings.hyphenated.note": "in the language of the book, not always English",
  "settings.hyphenated.whole": "whole words",
  "settings.hyphenated.broken": "broken with a hyphen",

  /* Reading */
  "settings.flow": "Flow",
  "settings.flow.note": "turned in pages, or one running column",
  "settings.flow.page": "Pages",
  "settings.flow.scroll": "One column",
  "settings.spread": "Spread",
  "settings.spread.note": "two pages and a gutter, on a window wide enough to hold them",
  "settings.spread.one": "one page",
  "settings.spread.two": "two pages",
  "settings.contents.note": "the chapters and their folios, along the edge of the page",
  "settings.contents.away": "put away",
  "settings.contents.edge": "along the edge",
  "settings.notes": "Notes",
  "settings.notes.note": "where your own marks are shown",
  "settings.notes.margin": "The margin",
  "settings.notes.inline": "The text",
  "settings.clickToTurn": "Click to turn the page",
  "settings.clickToTurn.thirds": "the outer thirds",
  "settings.hideChrome": "Hide the running head and folio",
  "settings.hideChrome.reading": "while reading",
  "settings.never": "never",
  "settings.ink": "Marking ink",
  "settings.ink.note": "the ink a new mark is made in; the proof above shows it",
  "settings.translateTo": "Translate into",
  "settings.translateTo.note":
    "the language a passage is put into when one is asked for",
  "settings.lang": "Interface language",
  "settings.lang.note": "the language Rubric itself speaks, not the language of a book",
  "settings.lang.system": "As the system",

  /* Speech */
  "settings.speech.readAlong": "While you read along",
  "settings.speech.rendered": "A book rendered whole",
  "settings.rate": "Rate",
  "settings.rate.note": "how fast this Mac speaks, in words a minute",
  "settings.speakingVoice": "Speaking voice",
  "settings.speakingVoice.some": "the voices this Mac has for these languages",
  "settings.speakingVoice.none": "this Mac lists no voices",
  "settings.voice.system": "The system voice",
  "settings.hearParagraph": "Hear the paragraph above",
  "settings.readItAloud": "Read it aloud",
  "settings.narrationVoice": "Narration voice",
  "settings.narrationVoice.some":
    "the voice a whole book is rendered in; the studio is where one is fetched",
  "settings.narrationVoice.none":
    "no voice can render a book yet; the studio is where one is fetched",
  "settings.voice.best": "Best for the book",
  "settings.voice.toFetch": "{voice}, to fetch",
  "settings.footnotes": "Footnotes",
  "settings.footnotes.note": "what the author's notes do to a reading aloud",
  "settings.footnotes.skip": "Left out",
  "settings.footnotes.after": "After the paragraph",
  "settings.footnotes.inline": "Where the mark stands",
  "settings.pauseSentence": "After a sentence",
  "settings.pauseSentence.note":
    "the breath between one sentence and the next, in milliseconds",
  "settings.pauseParagraph": "After a paragraph",
  "settings.pauseParagraph.note": "in milliseconds",
  "settings.pauseSection": "After a section",
  "settings.pauseSection.note":
    "and before and after a heading, and at a scene break",
  "settings.silence.none": "none",
  "settings.silence.noPause": "no pause",

  /* The proof, where no book is open. Melville, Moby-Dick, 1851 — out of
   * copyright, and a translation should use its own published translation or
   * two paragraphs of prose that shows a measure, a leading and a paragraph
   * space at once. */
  "settings.proof.opening":
    "Call me Ishmael. Some years ago — never mind how long precisely — having little or no money in my purse, and nothing particular to interest me on shore, I thought I would sail about a little and ",
  "settings.proof.marked": "see the watery part of the world",
  "settings.proof.second":
    "It is a way I have of driving off the spleen and regulating the circulation. Whenever I find myself growing grim about the mouth, I account it high time to get to sea as soon as I can.",
  /* The three lines of a stock's specimen block, each short enough to sit on
   * one line at the size prose is set in. */
  "settings.specimen.first": "Some years ago, having",
  "settings.specimen.second": "little or no money in",
  "settings.specimen.third": "my purse, and nothing",
  /* One line of a face's specimen, cut at the trim as a specimen line is. */
  "settings.faceLine.opening": "Some years ago, having little or no money in my purse, and ",
  "settings.faceLine.marked": "nothing particular",
  "settings.faceLine.closing":
    " to interest me on shore, I thought I would sail about a little",

  /* ---- The studio --------------------------------------------------------- */

  "studio.title": "studio",
  "studio.missing": "That book is not in the library.",
  "studio.length": {
    one: "{title} runs to {words} words in {count} chapter.",
    other: "{title} runs to {words} words in {count} chapters.",
  },
  "studio.noVoiceFor":
    "No voice on this machine reads {language} yet. Every voice the engine knows is below, with what each of them would need.",
  "studio.thisBooksLanguage": "this book's language",
  "studio.anotherLanguage": "another language",
  "studio.readBy":
    "Read by {voice}, at {rate} words a minute — the pace speech is set to — that comes to about {duration} of audio.",
  "studio.estimate":
    "At {rate} words a minute — the pace speech is set to — that comes to about {duration} of audio.",
  "studio.voiceStopped": "{voice} is the voice in hand and cannot read it yet. {reason}",
  "studio.impediment.language": "Reads {languages}. This book is in {language}.",
  "studio.impediment.fetch": "{size} to fetch before it can read.",
  "studio.languages.none": "no language it states",
  "studio.languages.and": "{list} and {last}",

  "studio.cost":
    "About {low} to {high}: {characters} characters at {service}'s published rate of {rateLow} to {rateHigh} for a million, in US dollars. It is an estimate — the rate is theirs and it changes, and the bill is theirs too.",
  "studio.cost.unknownRate":
    "{characters} characters would be sent to the service behind {voice} and billed to your key. This page does not know that service's rate, so it will not guess at the figure.",
  "studio.cost.carried":
    "Chapters already rendered are not asked for again, so carrying on costs less than this.",

  "studio.group.here": "on this Mac",
  "studio.group.toFetch": "to fetch first",
  "studio.group.keys": "with a key of your own",
  "studio.group.rendering": "the rendering",
  "studio.group.waysOut": "two ways out",
  "studio.here.none": "This machine offers no voice of its own.",
  "studio.toFetch.none": "Nothing waiting to be fetched.",
  "studio.fetch": "Fetch",
  "studio.fetching": "Fetching",

  "studio.key.held": "A key is kept for this service.",
  "studio.key.none": "No key yet.",
  "studio.key.field": "{service} key",
  "studio.key.paste": "paste the key",
  "studio.key.replace": "paste another key to replace it",
  "studio.key.hint":
    "Kept with the library, and sent nowhere but the service it belongs to.",
  "studio.key.keep": "Keep the key",
  "studio.service.noVoices":
    "No voice came back from {service}. The key may be for another product, or the service may be unreachable.",
  "studio.service.appearWithKey":
    "Voices from {service} appear here once a key is kept. Nothing is sent anywhere until one is.",
  "studio.service.billed": "{service}, billed to your key",
  "studio.service.azure.aside":
    "Azure wants a region as well as a key. Write it in front of the key with a colon between, as the portal page prints it.",
  "studio.service.azure.malformed":
    "This is a key on its own. Azure wants the region in front of it, with a colon between.",

  "studio.progress.rendering": "Chapter {chapter} of {total}. {duration} of audio so far.",
  "studio.progress.queued":
    "Stopped after chapter {chapter} of {total}, with {duration} of audio kept. Carrying on begins where it left off.",
  "studio.progress.ready": {
    one: "Rendered whole: {count} chapter, {duration} of audio.",
    other: "Rendered whole: {count} chapters, {duration} of audio.",
  },
  "studio.progress.failed": "The rendering stopped before the end of the book.",
  "studio.progress.none": "Nothing rendered yet.",
  "studio.renderedBy": "Read by {voice}.",

  "studio.begin": "Begin the rendering",
  "studio.carryOn": "Carry on",
  "studio.stopRendering": "Stop the rendering",
  "studio.discard": "Throw the audio away",
  "studio.discard.frees":
    "Throwing it away frees about {size} and leaves the book itself untouched.",
  "studio.chooseUsableVoice":
    "Choose a voice that can read this book, or settle what the one above needs, and the rendering can begin.",
  "studio.noVoiceToRender": "There is no voice to render with yet.",

  "studio.m4b": "An M4B",
  "studio.m4b.note": "one file with chapter marks and the cover in it, for other players",
  "studio.folder": "A folder of chapters",
  "studio.folder.note":
    "one file a chapter, uncompressed, with the cover and a playlist beside them",
  "studio.write": "Write it",
  "studio.writing": "Writing",
  "studio.written": "Written to {where}.",

  /* ---- A fixed-layout book: the PDF surface ------------------------------- */

  "pdf.opening": "Opening the file.",
  "pdf.failed": "The file did not open.",
  "pdf.password": "Password",
  "pdf.locked": "This file is locked.",
  "pdf.wrongPassword": "That password did not open it.",
  /** Unlocks the file the field above it belongs to. */
  "pdf.unlock": "Open it",
  "pdf.fitWidth": "Fit width",
  "pdf.pageFailed": "Page {page} did not draw.",

  /* ---- A fixed-layout book: the comic surface ---------------------------- */

  "comic.opening": "Opening the archive.",
  "comic.failed": "The archive did not open.",
  "comic.empty": "This archive holds no pages.",
  "comic.pageAlt": "Page {page}",
  "comic.pageFailed": "Page {page} did not unpack.",
  "comic.unpacking": "Unpacking page {page}.",
  "comic.lastPage": "the last page",
  "comic.lastPages": "the last pages",
  "comic.pagesLeft": { one: "{count} page left", other: "{count} pages left" },

  /* ---- The page a fixed-layout book is open at --------------------------- */

  "page.number": "Page number",
  "page.ofTotal": "Page {page} of {pages}",
  /* The two halves of the same line, because the field the reader types a page
   * into stands between them. Nothing else in the product is set this way. */
  "page.before": "Page",
  "page.after": "of {pages}",
};

export default en;
