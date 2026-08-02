/* Русский. The catalogue, key for key against English.
 *
 * ---- What this translation holds itself to -------------------------------
 *
 *  - The reader is addressed as «вы», lower case, everywhere. Never «Вы»: a
 *    capital there is a letter to one person, not an interface.
 *  - Quotation marks are «ёлочки» wherever the product quotes something, and
 *    the machinery does that for us — `quote()` in lib/i18n.ts already returns
 *    « » for Russian, so a title or a search word arrives quoted and no message
 *    here writes a quotation mark around a parameter. „Лапки“ are what would go
 *    inside a «…», and nothing in this catalogue nests that deep.
 *  - The dash is an em dash with a non-breaking space in front of it, and that
 *    space is written as the escape \u00A0 rather than typed as an invisible
 *    character, so that a reviewer can see it in the diff and a stray ordinary
 *    space cannot hide in it. The same escape stands between a figure and a
 *    shortened unit — `{size} КБ`, `{hours} ч` — which must not break either.
 *    A hyphen is never used for a dash.
 *  - Controls are verbs in the infinitive or verbal nouns: «Добавить книгу»,
 *    «Продолжить чтение», «Отменить», «Закрыть». Never «Добавление».
 *  - Four plural categories, always: one, few, many, other. `other` is the one
 *    Russian reaches for fractions — «1,5 книги» — so it carries the genitive
 *    singular, the same word as `few`, and is not a copy of `many`.
 *  - Typography is named in Russian: интерлиньяж, кегль, полоса набора,
 *    колонтитул, колонцифра, выключка, отбивка, колофон.
 *  - Paper and ink are named for the pigment: киноварь, охра, ярь-медянка,
 *    лазурь; the stock called Ink is «Чёрная», the paper, not the fluid.
 *  - «ё» is written where it belongs — всё, её, ещё, чёрный, начнётся. The
 *    product sets stress for its own narration and a catalogue that spells «е»
 *    for «ё» teaches it to mispronounce.
 *  - Russian runs about a quarter longer than English, and several of these
 *    stand in a narrow panel, so the short ones are kept short.
 *
 * ---- Cases, and parameters that arrive in the nominative ------------------
 *
 * A parameter is a noun somebody else chose: a chapter title, a book title, a
 * language from Intl.DisplayNames, a service's own name. It arrives in the
 * nominative and Russian cannot bend it afterwards. Every sentence here is
 * therefore built so the parameter can stay in the nominative — a colon, a
 * dash, a comma, or a construction that governs the nominative — rather than
 * put behind a preposition that would demand a case the parameter does not
 * have. Where English writes "Reads {languages}. This book is in {language}."
 * this writes «Читает {languages}. Язык книги — {language}.», because
 * «на {language}» would produce «на русский».
 *
 * Three departures are documented where they stand: `duration.hoursMinutes`,
 * `log.since`, and the proof and specimen prose, which is Chekhov rather than
 * a transliteration of Melville. */

import type { Catalogue } from "../lib/i18n";

export const ru: Catalogue = {
  /* ---- The application ---------------------------------------------------- */

  /** The name of the product, which is a name and not a word to be translated;
   * it is set in Latin on the rail beside Russian, as OpenAI and Calibre are. */
  "app.name": "Rubric",

  /* ---- The rail: the places, and the errands ------------------------------ */

  "nav.library": "Библиотека",
  "nav.log": "Дневник чтения",
  "nav.catalogues": "Каталоги",
  "nav.quotations": "Выписки",
  "nav.find": "Поиск",
  "nav.import": "Импорт",
  "nav.settings": "Настройки",

  /* ---- Words on controls, wherever they stand ----------------------------- */

  "action.close": "Закрыть",
  "action.remove": "Удалить",
  "action.keep": "Оставить",
  "action.tryAgain": "Повторить",
  "action.done": "Готово",
  "action.stop": "Остановить",
  /* Пауза/Продолжить is the pair a Russian listener reaches for; «Приостановить»
   * is correct and nobody says it. */
  "action.pause": "Пауза",
  "action.resume": "Продолжить",
  "action.search": "Найти",
  "action.readAloud": "Озвучить",
  "action.stopReadingAloud": "Остановить озвучивание",
  "action.audiobook": "Аудиокнига",
  "action.marks": "Пометки",
  "action.backToBook": "Вернуться к книге",
  "action.backToLibrary": "Вернуться в библиотеку",
  "action.previousPage": "Предыдущая страница",
  "action.nextPage": "Следующая страница",
  /* The pairs on a Stepper: what the reader is asking for. */
  "action.smaller": "Мельче",
  "action.larger": "Крупнее",
  "action.slower": "Медленнее",
  "action.faster": "Быстрее",
  "action.narrower": "Уже",
  "action.wider": "Шире",
  "action.tighter": "Плотнее",
  "action.looser": "Свободнее",
  "action.shorter": "Короче",
  "action.longer": "Длиннее",

  /* ---- The control vocabulary's own defaults (components/ui.tsx) ---------- */

  "ui.working": "Выполняется",
  "ui.clear": "Очистить",
  /** The name of a search field. The word on the button that runs one is
   * `action.search`, and in Russian the two are not the same word at all:
   * «Поиск» names the field, «Найти» is the errand. */
  "ui.search": "Поиск",
  "ui.less": "Меньше",
  "ui.more": "Больше",
  "ui.toggleName": "{label}, {word}",
  "ui.stepperName": "{action}, {label}",
  /** Figure and unit, held together: «14 пикс», never broken across a line. */
  "ui.figureUnit": "{figure}\u00A0{unit}",

  /* ---- Durations, as a person says them out loud -------------------------- */

  /* Departure, and the same one English documents from the other side.
   * `duration()` selects on hours and passes minutes as a plain parameter, so
   * the minutes noun cannot be inflected: «2 часа 22 минуты» and «2 часа
   * 21 минуты» would come out of one template and one of them is wrong. Russian
   * cannot hide that the way English nearly can, so the pair is set in the
   * standard abbreviations, which take no ending: «2 ч 22 мин». Both parts are
   * abbreviated rather than one, because «2 часа 22 мин» mixes two registers in
   * one breath. The four categories are identical on purpose; the shape is kept
   * so the catalogues compare, and so that a second count in i18n.ts — which is
   * what would fix this properly — has somewhere to land. */
  "duration.hoursMinutes": {
    one: "{hours}\u00A0ч {minutes}\u00A0мин",
    few: "{hours}\u00A0ч {minutes}\u00A0мин",
    many: "{hours}\u00A0ч {minutes}\u00A0мин",
    other: "{hours}\u00A0ч {minutes}\u00A0мин",
  },
  "duration.hours": {
    one: "{hours} час",
    few: "{hours} часа",
    many: "{hours} часов",
    other: "{hours} часа",
  },
  "duration.minutes": {
    one: "{minutes} минута",
    few: "{minutes} минуты",
    many: "{minutes} минут",
    other: "{minutes} минуты",
  },
  "duration.seconds": {
    one: "{seconds} секунда",
    few: "{seconds} секунды",
    many: "{seconds} секунд",
    other: "{seconds} секунды",
  },
  "duration.about": "около {duration}",
  "duration.lessThanAMinute": "меньше минуты",
  "duration.underAMinute": "менее минуты",

  /* ---- Units -------------------------------------------------------------- */

  "unit.px": "пикс",
  "unit.pixels": {
    one: "{count} пиксель",
    few: "{count} пикселя",
    many: "{count} пикселей",
    other: "{count} пикселя",
  },
  /** A measure is counted in знаки, which is what a compositor calls them. */
  "unit.characters": {
    one: "{count} знак",
    few: "{count} знака",
    many: "{count} знаков",
    other: "{count} знака",
  },
  "unit.milliseconds": {
    one: "{count} миллисекунда",
    few: "{count} миллисекунды",
    many: "{count} миллисекунд",
    other: "{count} миллисекунды",
  },
  /** Leading, said as a compositor says it: «1,5 кегля». */
  "unit.timesTheSize": "{times} кегля",
  "unit.wordsAMinute": {
    one: "{count} слово в минуту",
    few: "{count} слова в минуту",
    many: "{count} слов в минуту",
    other: "{count} слова в минуту",
  },
  "unit.bytes": {
    one: "{count} байт",
    few: "{count} байта",
    many: "{count} байт",
    other: "{count} байта",
  },
  "unit.kilobytes": "{size}\u00A0КБ",
  "unit.megabytes": "{size}\u00A0МБ",
  "unit.gigabytes": "{size}\u00A0ГБ",
  /** US dollars. Russian sets the sign after the figure, and holds it there. */
  "unit.dollars": "{amount}\u00A0$",

  /* ---- The mark for a further section, where the type has to carry one ---- */

  "mark.section": "§",

  /* ---- What is said about a book ------------------------------------------ */

  "book.chapterNumber": "Глава {number}",
  "book.words": {
    one: "{count} слово",
    few: "{count} слова",
    many: "{count} слов",
    other: "{count} слова",
  },
  "book.chapters": {
    one: "{count} глава",
    few: "{count} главы",
    many: "{count} глав",
    other: "{count} главы",
  },
  /** Said of a книга, which is feminine: «прочитана». */
  "book.finished": "прочитана",
  "book.percentIn": "прочитано {percent}",
  "book.noStoredFile": "Файл этой книги не сохранён.",

  /* ---- Formats, as the index and the catalogue set them ------------------- */

  "format.epub": "epub",
  "format.fb2": "fb2",
  "format.mobi": "mobi",
  "format.azw3": "azw3",
  "format.pdf": "pdf",
  "format.txt": "текст",
  "format.html": "html",
  "format.markdown": "markdown",
  "format.cbz": "комикс",
  "format.unknown": "файл",

  /* ---- Paper stocks. Named for the pigment, not for the dictionary -------- */

  "stock.auto": "Автоматически",
  "stock.auto.note": "как в системе",
  "stock.paper": "Бумага",
  "stock.paper.note": "тёплый белый",
  "stock.linen": "Лён",
  "stock.linen.note": "теплее, мягче",
  "stock.newsprint": "Газетная",
  "stock.newsprint.note": "холодный серый",
  "stock.sepia": "Сепия",
  "stock.sepia.note": "состаренная, без бликов",
  "stock.dusk": "Сумерки",
  "stock.dusk.note": "под вечер",
  "stock.slate": "Сланец",
  "stock.slate.note": "тёмный, холодный",
  "stock.night": "Ночь",
  "stock.night.note": "тёмный, тёплый",
  /** The stock, not the fluid: «Чёрная» бумага. */
  "stock.ink": "Чёрная",
  "stock.ink.note": "предельный контраст",

  /* ---- Reading faces. The names themselves stay in Latin ------------------ */

  "face.literata": "Literata",
  "face.literata.note": "создана для экранов",
  "face.garamond": "EB Garamond",
  "face.garamond.note": "антиква старого стиля, спокойная",
  "face.vollkorn": "Vollkorn",
  "face.vollkorn.note": "плотнее, теплее",

  /* ---- The reader's four inks --------------------------------------------- */

  "ink.rubric": "Киноварь",
  "ink.ochre": "Охра",
  "ink.verdigris": "Ярь-медянка",
  "ink.azure": "Лазурь",

  /* ---- The languages the interface speaks --------------------------------- */

  "lang.en": "Английский",
  "lang.de": "Немецкий",
  "lang.ru": "Русский",

  /* ---- The library -------------------------------------------------------- */

  "library.head": "библиотека",
  "library.list": "Библиотека",
  "library.arriving": "Поступают",
  "library.count": {
    one: "{count} книга",
    few: "{count} книги",
    many: "{count} книг",
    other: "{count} книги",
  },
  /** «из» governs the genitive, so the noun follows the numeral in that case:
   * «1 из 1 книги», «3 из 12 книг», «2 из 21 книги». */
  "library.countOf": {
    one: "{shown} из {count} книги",
    few: "{shown} из {count} книг",
    many: "{shown} из {count} книг",
    other: "{shown} из {count} книги",
  },
  "library.shownAs": "Вид библиотеки",
  "library.way.shelves": "полки",
  "library.way.index": "список",
  "library.empty": "Здесь пока пусто. Перетащите EPUB в любое место этой страницы.",
  "library.noMatch": "Ни одна книга здесь не отзывается на {query}.",
  "library.addBook": "Добавить книгу",
  "library.filter": "Отбор по названию или автору",
  "library.order": "Порядок",
  "library.order.added": "по добавлению",
  "library.order.read": "по чтению",
  "library.order.author": "по автору",
  "library.order.title": "по названию",
  "library.noAuthor": "автор не указан",
  "library.chosen": {
    one: "выбрана {count} книга",
    few: "выбрано {count} книги",
    many: "выбрано {count} книг",
    other: "выбрано {count} книги",
  },
  "library.chooseNone": "Снять выбор",
  "library.hint":
    "Нажмите на книгу, чтобы читать её. С клавишей Command можно выбрать несколько, с Shift\u00A0— всё подряд; выбранные удаляются вместе.",
  "library.nothingMarked": "Ни одна книга ещё не открыта, поэтому пометок нет.",

  /* The removal question. Three whole sentences, and the place kept is said the
   * way a person says it — «где вы остановились», not «прогресс». */
  "library.remove.one":
    "Удалить {first} из библиотеки? Вместе с ней исчезнут пометки и место, где вы остановились.",
  "library.remove.two":
    "Удалить {first} и {second} из библиотеки? Вместе с ними исчезнут пометки и места, где вы остановились.",
  /** «Удалить» takes the accusative: «ещё 1 книгу», «ещё 2 книги», «ещё 5 книг». */
  "library.remove.many": {
    one: "Удалить {first}, {second} и ещё {count} книгу из библиотеки? Вместе с ними исчезнут пометки и места, где вы остановились.",
    few: "Удалить {first}, {second} и ещё {count} книги из библиотеки? Вместе с ними исчезнут пометки и места, где вы остановились.",
    many: "Удалить {first}, {second} и ещё {count} книг из библиотеки? Вместе с ними исчезнут пометки и места, где вы остановились.",
    other:
      "Удалить {first}, {second} и ещё {count} книги из библиотеки? Вместе с ними исчезнут пометки и места, где вы остановились.",
  },

  /* ---- The shelves -------------------------------------------------------- */

  "library.shelf.readingNow": "Читаете сейчас",
  "library.shelf.recentlyAdded": "Недавно добавленные",
  "library.shelf.neverOpened": "Ни разу не открытые",

  /* ---- What a book has been read aloud into, on its row ------------------- */

  "library.narration.ready": "{duration} озвучки",
  "library.narration.rendering": "идёт озвучивание, глава {chapter} из {total}",
  "library.narration.queued": "ждёт озвучивания",
  "library.narration.failed": "озвучивание прервалось",

  /* ---- The hero ----------------------------------------------------------- */

  "hero.label": "Книга в руках",
  "hero.inHand": "в руках",
  "hero.next": "на очереди",
  "hero.continue": "Продолжить чтение",
  "hero.start": "Начать чтение",
  "hero.dots": "Начатые книги",

  /* ---- One line of the index ---------------------------------------------- */

  "entry.dismiss": "Убрать из списка",
  "entry.audiobookOf": "Аудиокнига: {title}",
  "entry.chosen": "выбрана",

  /* ---- Getting a book in -------------------------------------------------- */

  "import.address": "Адрес книги",
  "import.addressPlaceholder": "Вставьте адрес",
  "import.add": "Добавить книгу",
  "import.chooseFile": "Выбрать файл",
  "import.idle": "или перетащите файл в любое место этой страницы",
  "import.release": "отпустите, чтобы добавить",
  "import.panelOpen": "открыто окно выбора файла",
  "import.readingFile": "читается файл",
  "fetch.working": "загрузка",
  "fetch.fromHost": "загрузка с {host}",

  /* ---- What the engine said when it would not say it itself --------------- */

  "error.unknown": "не получилось",

  /* ---- The reading page --------------------------------------------------- */

  "reader.chapterFailed": "Глава не открылась.",
  "reader.pageOf": "{page} из {pages}",
  /** «около» governs the genitive: «около 1 минуты», «около 5 минут». */
  "reader.minutesLeft": {
    one: "до конца главы около {count} минуты",
    few: "до конца главы около {count} минут",
    many: "до конца главы около {count} минут",
    other: "до конца главы около {count} минуты",
  },
  "reader.underAMinuteLeft": "до конца главы меньше минуты",

  /* ---- The contents, standing along the leading edge ---------------------- */

  "contents.name": "Оглавление",
  "contents.none": "В этой книге главы не названы.",
  "contents.placesKept": "Закладки",

  /* ---- The ribbon at the head of the page --------------------------------- */

  "ribbon.keep": "Заложить страницу",
  "ribbon.remove": "Снять закладку",

  /* ---- The strip at the foot of the page ---------------------------------- */

  "furniture.label": "Низ страницы",
  "furniture.hint":
    "Страница переворачивается щелчком по внешнему краю или стрелками. Command-K находит главу, отрывок или другую книгу.",
  "furniture.contents.standing": "раскрыто",

  /* ---- What the passage in hand offers ------------------------------------ */

  "selection.label": "Выбранный отрывок",
  "selection.markIn": "Выделить цветом",
  "selection.mark": "Выделить",
  "selection.note": "Заметка",
  "selection.copy": "Копировать",
  "selection.lookUp": "Словарь",
  "selection.translate": "Перевести",
  /* The letter that runs each word, and it is that word's own initial. The six
   * words above were chosen so that six different letters fall out of them:
   * Выделить, Заметка, Копировать, Словарь, Перевести, Озвучить. Change a word
   * here and its letter changes with it, or the keyboard stops matching the
   * screen. They are Cyrillic, which is what a reader typing Russian has under
   * their fingers. */
  "selection.mark.key": "в",
  "selection.note.key": "з",
  "selection.copy.key": "к",
  "selection.lookUp.key": "с",
  "selection.translate.key": "п",
  "selection.readAloud.key": "о",

  /* ---- The live voice ----------------------------------------------------- */

  "speech.label": "Чтение вслух",
  "speech.pace": "Темп",

  /* ---- A rendered book, being listened to --------------------------------- */

  "listening.label": "Прослушивание",
  "listening.back": "Назад",
  "listening.forward": "Вперёд",
  "listening.speed": "Скорость",
  "listening.speedSpoken": "{rate} от собственного темпа голоса",
  "listening.follow": "Следить",
  "listening.sleep": "Таймер сна",
  "listening.sleepIn": "Выключить через",
  "listening.sleepMinutes": {
    one: "{count} минута",
    few: "{count} минуты",
    many: "{count} минут",
    other: "{count} минуты",
  },
  /** «через» takes the accusative: «через 1 минуту», «через 5 минут». */
  "listening.sleepSet": {
    one: "Выключить через {count} минуту",
    few: "Выключить через {count} минуты",
    many: "Выключить через {count} минут",
    other: "Выключить через {count} минуты",
  },
  "listening.notAtAll": "Не выключать",

  /* ---- The marks in a book, as a page of extracts ------------------------- */

  "quotations.title": "выписки",
  "quotations.count": {
    one: "{count} выписка",
    few: "{count} выписки",
    many: "{count} выписок",
    other: "{count} выписки",
  },
  "quotations.empty":
    "В этой книге пока ничего не помечено. Выделите отрывок при чтении\u00A0— он окажется здесь.",
  /** {where} is a chapter title and arrives in the nominative, so it is set off
   * by a comma rather than put behind «в», which would ask for another case. */
  "quotations.open": "Открыть отрывок, {where}",
  "quotations.removeIn": "Удалить отрывок, {where}",
  "quotations.removeIt": "Удалить",
  "quotations.keepIt": "Оставить",

  /* ---- The sheet Translate opens ------------------------------------------ */

  /* {language} comes from Intl.DisplayNames — «русский», «немецкий» — in the
   * nominative. «на {language}» works because the accusative of a masculine
   * inanimate is the nominative; «в {language}» or «с {language}» would not,
   * and those sentences are built to keep the name in the nominative instead. */
  "translation.into": "На {language}",
  "translation.asking": "Просим перевод на {language}.",
  "translation.byService": "Перевод: {service}.",
  "translation.fromByService": "Язык оригинала: {language}. Перевод: {service}.",
  "translation.keyLocation":
    "Ключ службы перевода хранится вместе с библиотекой, под именем translate_key.",
  "translation.nothing": "Служба ничего не ответила.",
  "translation.refused": "Отрывок не переведён.",

  /* ---- The command surface ------------------------------------------------ */

  "palette.find": "Найти главу, отрывок, книгу",
  "palette.findChapter": "Найти главу",
  "palette.matches": "Совпадения",
  "palette.kind.chapter": "глава",
  "palette.kind.placeKept": "закладка",
  "palette.command.log": "дневник чтения",
  "palette.command.colophon": "колофон",
  "palette.command.index": "список",
  "palette.stock": "сорт бумаги",
  "palette.stockInUse": "сорт бумаги, выбран",

  /* ---- The colophon ------------------------------------------------------- */

  "colophon.title": "колофон",
  /* «выключка влево» is the compositor's name for a ragged right edge, and
   * «выключка по формату» for a justified one. The stock is named after the
   * word «бумага» with nothing governing it, so its own name stays nominative. */
  "colophon.setting.ragged":
    "Набрано гарнитурой {face}, кегль {size}\u00A0пт, интерлиньяж {leading}, полоса набора {measure} знаков, выключка влево, бумага {stock}.",
  "colophon.setting.justified":
    "Набрано гарнитурой {face}, кегль {size}\u00A0пт, интерлиньяж {leading}, полоса набора {measure} знаков, выключка по формату, бумага {stock}.",
  "colophon.copy": {
    one: "Этот экземпляр\u00A0— {format} из {source}. В нём {count} глава, около {words} слов, {reading} чтения.",
    few: "Этот экземпляр\u00A0— {format} из {source}. В нём {count} главы, около {words} слов, {reading} чтения.",
    many: "Этот экземпляр\u00A0— {format} из {source}. В нём {count} глав, около {words} слов, {reading} чтения.",
    other:
      "Этот экземпляр\u00A0— {format} из {source}. В нём {count} главы, около {words} слов, {reading} чтения.",
  },
  "colophon.noBook":
    "Ни одна книга не открыта. Набор, описанный выше, действует для всех книг библиотеки.",
  "colophon.changed": "Гарнитура, кегль, полоса набора и бумага меняются в настройках.",
  /* The format named inside a sentence. Russian has no articles; what English
   * carries in «an» this carries in the word «файл» in front of the format. */
  "colophon.format.epub": "файл EPUB",
  "colophon.format.fb2": "файл FB2",
  "colophon.format.mobi": "файл MOBI",
  "colophon.format.azw3": "файл AZW3",
  "colophon.format.pdf": "файл PDF",
  "colophon.format.txt": "простой текстовый файл",
  "colophon.format.html": "файл HTML",
  "colophon.format.markdown": "файл Markdown",
  "colophon.format.cbz": "архив комикса",
  "colophon.format.unknown": "файл неизвестного формата",

  /* ---- The reading log ---------------------------------------------------- */

  "log.title": "дневник чтения",
  "log.failed": "Дневник не удалось прочитать.",
  "log.none": "Пока ничего не записано. Время считается, пока книга открыта.",
  /* Departure. «с» governs the genitive, and a date with a day in it already
   * arrives that way from Intl — «с 12 марта 2026 г.» is right. A month on its
   * own arrives nominative — «март 2026 г.» — and «с март 2026 г.» is wrong.
   * The fix belongs where the date is made, not here: Log.tsx should ask for a
   * genitive month, or pass a full date, and then this line is correct in every
   * case it is used in. */
  "log.since": "с {when}",
  "log.total": {
    one: "Вы читали {duration} {since}, всего {count} книгу.",
    few: "Вы читали {duration} {since}, всего {count} книги.",
    many: "Вы читали {duration} {since}, всего {count} книг.",
    other: "Вы читали {duration} {since}, всего {count} книги.",
  },
  "log.totalOnly": "Вы читали {duration} {since}.",
  "log.finished": {
    one: "Из них вы дочитали {count} книгу.",
    few: "Из них вы дочитали {count} книги.",
    many: "Из них вы дочитали {count} книг.",
    other: "Из них вы дочитали {count} книги.",
  },
  "log.finishedNone.one": "Вы её ещё не дочитали.",
  "log.finishedNone.many": "Вы пока не дочитали ни одной.",
  "log.streak": {
    one: "Самый долгий ряд без пропусков\u00A0— {count} день.",
    few: "Самый долгий ряд без пропусков\u00A0— {count} дня.",
    many: "Самый долгий ряд без пропусков\u00A0— {count} дней.",
    other: "Самый долгий ряд без пропусков\u00A0— {count} дня.",
  },
  "log.today": "Сегодня вы читали {duration}.",
  "log.todayNone": "Сегодня вы ещё не читали.",
  "log.caption.weeks": "Каждая строка\u00A0— неделя, с понедельника по воскресенье.",
  "log.caption.longest":
    "Самый долгий день здесь\u00A0— {duration}, он занимает всю ширину столбца.",
  "log.caption.today": "Сегодняшний день\u00A0— красная линейка.",
  "log.caption.capped": {
    one: "Нарисована только последняя {count} неделя; в предложении выше учтены все.",
    few: "Нарисованы только последние {count} недели; в предложении выше учтены все.",
    many: "Нарисованы только последние {count} недель; в предложении выше учтены все.",
    other: "Нарисованы только последние {count} недели; в предложении выше учтены все.",
  },
  "log.column.week": "неделя",
  "log.column.minutes": "минуты",
  "log.todayWord": "Сегодня",
  "log.cell": "{when}, {duration}",
  "log.cellNone": "{when}, чтения не было",

  /* ---- Catalogues --------------------------------------------------------- */

  "catalogue.title": "каталоги",
  "catalogue.aCatalogue": "каталог",
  "catalogue.landed": "в библиотеке",
  "catalogue.address": "Адрес каталога",
  "catalogue.addressPlaceholder": "Вставьте адрес каталога",
  "catalogue.searchIn": "Искать в {catalogue}",
  "catalogue.searchAgain": "Искать снова",
  "catalogue.searchFor": "Искать {query}",
  "catalogue.hintAddress": "Введите адрес и нажмите Return.",
  "catalogue.hintWord": "Введите слово и нажмите Return.",
  /** Follows the address that was typed into the field beside it. */
  "catalogue.open": "Открыть",
  "catalogue.empty": "Здесь ничего нет.",
  "catalogue.nextPage": "Следующая страница",
  "catalogue.fetchingNextPage": "Загружается следующая страница",
  "catalogue.backToCatalogues": "Вернуться к каталогам",
  "catalogue.backTo": "Вернуться к {where}",
  "catalogue.known.standardEbooks": "Standard Ebooks",
  "catalogue.known.standardEbooks.note":
    "Книги из общественного достояния, заново набранные и вычитанные.",
  "catalogue.known.gutenberg": "Project Gutenberg",
  "catalogue.known.gutenberg.note":
    "Архив общественного достояния, который сканируют и набирают с 1971 года.",
  "catalogue.calibre": "Сервер Calibre",
  /* Название и пояснение стоят в одной строке, и она не переносится: длинное
   * пояснение обрезается само, а затем обрезает и название — «Сервер Calib…».
   * Поэтому здесь короче: без «его» и без «заканчивается». */
  "catalogue.calibre.note": "адрес оканчивается на /opds\u00A0— вставьте его выше",

  /* ---- The settings sheet ------------------------------------------------- */

  "settings.title": "настройки",
  "settings.groups": "Разделы настроек",
  "settings.foot":
    "Все настройки здесь действуют для всех книг библиотеки и хранятся вместе с ней.",

  /* The first chip says «Бумага» and is the same word as the stock called
   * Paper, so it takes `stock.paper`. */
  "settings.tab.type": "Шрифт",
  "settings.tab.setting": "Набор",
  "settings.tab.reading": "Чтение",
  "settings.tab.speech": "Речь",
  "settings.paperStock": "Сорт бумаги",
  "settings.howSet": "Как набран текст",

  /* Paper */
  "settings.paper.automatic": "как в системе; сейчас это {stock}",

  /* Type */
  "settings.readingFace": "Гарнитура для чтения",
  "settings.size": "Кегль",
  "settings.size.note": "кегль, которым набрана проза",
  "settings.measure": "Полоса набора",
  "settings.measure.note": "какой ширины идёт колонка текста",
  "settings.leading": "Интерлиньяж",
  "settings.leading.note": "расстояние между строками, в долях кегля",
  "settings.paragraphSpace": "Отбивка между абзацами",
  "settings.paragraphSpace.note":
    "книга либо делает абзацный отступ, либо отбивает абзацы; никогда и то и другое сразу",
  "settings.paragraphSpace.indented": "Абзацный отступ",
  "settings.paragraphSpace.half": "Полстроки",
  "settings.paragraphSpace.full": "Строка",

  /* How the text is set */
  "settings.setting.note": "И то и другое показано на образце выше так, как набрано.",
  "settings.justified": "Выключка",
  "settings.justified.note": "ровно по обоим краям или неровно справа",
  "settings.justified.ragged": "влево",
  "settings.justified.flush": "по формату",
  "settings.hyphenated": "Переносы",
  "settings.hyphenated.note": "по языку книги, а не всегда по-английски",
  "settings.hyphenated.whole": "целые слова",
  "settings.hyphenated.broken": "с переносом",

  /* Reading */
  "settings.flow": "Подача",
  "settings.flow.note": "текст листается страницами или идёт одной колонкой",
  "settings.flow.page": "Страницами",
  "settings.flow.scroll": "Одной колонкой",
  "settings.spread": "Разворот",
  "settings.spread.note": "две страницы и корешковое поле, если окно достаточно широкое",
  "settings.spread.one": "одна страница",
  "settings.spread.two": "две страницы",
  "settings.contents.note": "главы и колонцифры вдоль края страницы",
  "settings.contents.away": "убрано",
  "settings.contents.edge": "вдоль края",
  "settings.notes": "Заметки",
  "settings.notes.note": "где показаны ваши пометки",
  "settings.notes.margin": "На полях",
  "settings.notes.inline": "В тексте",
  "settings.clickToTurn": "Щелчок переворачивает страницу",
  "settings.clickToTurn.thirds": "по внешним третям",
  "settings.hideChrome": "Скрывать колонтитул и колонцифру",
  "settings.hideChrome.reading": "при чтении",
  "settings.never": "никогда",
  "settings.ink": "Чернила пометок",
  "settings.ink.note": "чернила, которыми делается новая пометка; образец выше показывает их",
  "settings.translateTo": "Переводить на",
  "settings.translateTo.note": "язык, на который переводится отрывок, когда его просят",
  "settings.lang": "Язык интерфейса",
  "settings.lang.note": "язык самого Rubric, а не язык книги",
  "settings.lang.system": "Как в системе",

  /* Speech */
  "settings.speech.readAlong": "Голос при чтении",
  "settings.speech.rendered": "Книга, озвученная целиком",
  "settings.rate": "Скорость",
  "settings.rate.note": "с какой скоростью говорит этот Mac, в словах в минуту",
  "settings.speakingVoice": "Голос чтения вслух",
  "settings.speakingVoice.some": "голоса, которые есть у этого Mac для этих языков",
  "settings.speakingVoice.none": "этот Mac не называет ни одного голоса",
  "settings.voice.system": "Системный голос",
  "settings.hearParagraph": "Послушать абзац выше",
  "settings.readItAloud": "Прочитать вслух",
  "settings.narrationVoice": "Голос озвучивания",
  "settings.narrationVoice.some":
    "голос, которым озвучивается вся книга; загрузить его можно в студии",
  "settings.narrationVoice.none":
    "пока ни один голос не может озвучить книгу; загрузить голос можно в студии",
  "settings.voice.best": "Лучший для книги",
  "settings.voice.toFetch": "{voice}, нужно загрузить",
  "settings.footnotes": "Сноски",
  "settings.footnotes.note": "что делать с авторскими примечаниями при чтении вслух",
  "settings.footnotes.skip": "Пропускать",
  "settings.footnotes.after": "После абзаца",
  "settings.footnotes.inline": "На месте знака",
  "settings.pauseSentence": "После предложения",
  "settings.pauseSentence.note":
    "вдох между одним предложением и следующим, в миллисекундах",
  "settings.pauseParagraph": "После абзаца",
  "settings.pauseParagraph.note": "в миллисекундах",
  "settings.pauseSection": "После раздела",
  "settings.pauseSection.note": "а также до и после заголовка и на разрыве сцены",
  "settings.silence.none": "нет",
  "settings.silence.noPause": "без паузы",

  /* The proof, where no book is open. Not Melville: the one Russian Moby-Dick
   * a reader would recognise is Бернштейн's, and it is in copyright until the
   * 2080s. A specimen in a language the reader does not read proves nothing
   * about a measure or a leading anyway, so this is Чехов, «Дама с собачкой»,
   * 1899 — out of copyright, and prose that shows a measure, a leading and a
   * paragraph space at once. */
  "settings.proof.opening":
    "Говорили, что на набережной появилось новое лицо: дама с собачкой. Дмитрий Дмитрич Гуров, проживший в Ялте уже две недели и привыкший тут, тоже стал интересоваться новыми лицами. Сидя в павильоне у Верне, он видел, как по набережной прошла ",
  "settings.proof.marked": "молодая дама, невысокого роста блондинка, в берете",
  "settings.proof.second":
    "И потом он встречал её в городском саду и на сквере, по нескольку раз в день. Она гуляла одна, всё в том же берете, с белым шпицем; никто не знал, кто она, и называли её просто так: дама с собачкой.",
  /* The three lines of a stock's specimen block, each short enough to sit on
   * one line at the size prose is set in, and cut at a word as a line is. */
  "settings.specimen.first": "Дмитрий Дмитрич Гуров,",
  "settings.specimen.second": "проживший в Ялте уже",
  "settings.specimen.third": "две недели, тоже стал",
  /* One line of a face's specimen, cut at the trim as a specimen line is. */
  "settings.faceLine.opening":
    "Сидя в павильоне у Верне, он видел, как по набережной прошла ",
  "settings.faceLine.marked": "молодая дама",
  "settings.faceLine.closing":
    ", невысокого роста блондинка, в берете; за нею бежал белый шпиц",

  /* ---- The studio --------------------------------------------------------- */

  "studio.title": "студия",
  "studio.missing": "Этой книги нет в библиотеке.",
  /** The title arrives quoted and nominative, so it stands before a colon. */
  "studio.length": {
    one: "{title}: {words} слов в {count} главе.",
    few: "{title}: {words} слов в {count} главах.",
    many: "{title}: {words} слов в {count} главах.",
    other: "{title}: {words} слов в {count} главах.",
  },
  /* {language} is a language name in the nominative, or the two words below
   * when the engine has none. «читает {language} язык» keeps it there;
   * «читает на {language}» would ask for a case it cannot have. */
  "studio.noVoiceFor":
    "Ни один голос на этом компьютере пока не читает {language} язык. Ниже\u00A0— все голоса, какие знает движок, и то, что нужно каждому из них.",
  /** Stands in the sentence above in place of a language name: «этот язык». */
  "studio.thisBooksLanguage": "этот",
  /** Stands in `studio.impediment.language`: «Язык книги — другой». */
  "studio.anotherLanguage": "другой",
  "studio.readBy":
    "Читает {voice}. При {rate} словах в минуту\u00A0— с такой скоростью настроена речь\u00A0— это примерно {duration} звучания.",
  "studio.estimate":
    "При {rate} словах в минуту\u00A0— с такой скоростью настроена речь\u00A0— это примерно {duration} звучания.",
  "studio.voiceStopped": "Сейчас выбран {voice}, и он пока не может прочитать эту книгу. {reason}",
  "studio.impediment.language": "Читает {languages}. Язык книги\u00A0— {language}.",
  "studio.impediment.fetch": "Перед чтением нужно загрузить {size}.",
  "studio.languages.none": "язык не указан",
  "studio.languages.and": "{list} и {last}",

  "studio.cost":
    "Примерно от {low} до {high}: {characters} знаков по объявленной цене {service}\u00A0— от {rateLow} до {rateHigh} за миллион, в долларах США. Это оценка: цена чужая и меняется, и счёт тоже чужой.",
  "studio.cost.unknownRate":
    "{characters} знаков будут отправлены службе, которая стоит за {voice}, и оплачены по вашему ключу. Эта страница не знает её цен и не станет гадать о сумме.",
  "studio.cost.carried":
    "Уже озвученные главы заново не запрашиваются, поэтому продолжение обойдётся дешевле.",

  "studio.group.here": "на этом Mac",
  "studio.group.toFetch": "сначала загрузить",
  "studio.group.keys": "по вашему ключу",
  "studio.group.rendering": "озвучивание",
  "studio.group.waysOut": "два способа сохранить",
  "studio.here.none": "У этого компьютера нет своих голосов.",
  "studio.toFetch.none": "Загружать нечего.",
  "studio.fetch": "Загрузить",
  "studio.fetching": "Загрузка",

  "studio.key.held": "Для этой службы сохранён ключ.",
  "studio.key.none": "Ключа пока нет.",
  "studio.key.field": "Ключ {service}",
  "studio.key.paste": "вставьте ключ",
  "studio.key.replace": "вставьте другой ключ, чтобы заменить этот",
  "studio.key.hint":
    "Хранится вместе с библиотекой и отправляется только той службе, которой принадлежит.",
  "studio.key.keep": "Сохранить ключ",
  "studio.service.noVoices":
    "От {service} не пришло ни одного голоса. Возможно, ключ от другого продукта или служба недоступна.",
  "studio.service.appearWithKey":
    "Голоса {service} появятся здесь, как только будет сохранён ключ. До этого никуда ничего не отправляется.",
  "studio.service.billed": "{service}, оплата по вашему ключу",
  "studio.service.azure.aside":
    "Azure нужен не только ключ, но и регион. Напишите его перед ключом через двоеточие\u00A0— так, как это напечатано на странице портала.",
  "studio.service.azure.malformed":
    "Это только ключ. Azure нужен ещё и регион перед ним, через двоеточие.",

  "studio.progress.rendering": "Глава {chapter} из {total}. Пока {duration} звучания.",
  "studio.progress.queued":
    "Остановлено после главы {chapter} из {total}, сохранено {duration} звучания. Продолжение начнётся с того же места.",
  "studio.progress.ready": {
    one: "Озвучено целиком: {count} глава, {duration} звучания.",
    few: "Озвучено целиком: {count} главы, {duration} звучания.",
    many: "Озвучено целиком: {count} глав, {duration} звучания.",
    other: "Озвучено целиком: {count} главы, {duration} звучания.",
  },
  "studio.progress.failed": "Озвучивание прервалось, не дойдя до конца книги.",
  "studio.progress.none": "Пока ничего не озвучено.",
  "studio.renderedBy": "Читает {voice}.",

  "studio.begin": "Начать озвучивание",
  "studio.carryOn": "Продолжить",
  "studio.stopRendering": "Остановить озвучивание",
  "studio.discard": "Удалить озвучку",
  "studio.discard.frees":
    "Удаление освободит примерно {size}, а сама книга останется нетронутой.",
  "studio.chooseUsableVoice":
    "Выберите голос, который может прочитать эту книгу, или дайте нужное тому, что выше,\u00A0— и озвучивание начнётся.",
  "studio.noVoiceToRender": "Озвучивать пока нечем.",

  "studio.m4b": "Файл M4B",
  "studio.m4b.note": "один файл с метками глав и обложкой внутри, для других проигрывателей",
  "studio.folder": "Папка с главами",
  "studio.folder.note": "по файлу на главу, без сжатия, рядом обложка и плейлист",
  "studio.write": "Записать",
  "studio.writing": "Запись",
  "studio.written": "Записано в {where}.",

  /* ---- A fixed-layout book: the PDF surface ------------------------------- */

  "pdf.opening": "Файл открывается.",
  "pdf.failed": "Файл не открылся.",
  "pdf.password": "Пароль",
  "pdf.locked": "Этот файл заперт.",
  "pdf.wrongPassword": "Этот пароль не подошёл.",
  /** Unlocks the file the field above it belongs to, and so is not the same
   * word as `catalogue.open`, which follows an address. */
  "pdf.unlock": "Отпереть",
  "pdf.fitWidth": "По ширине",
  "pdf.pageFailed": "Страница {page} не нарисовалась.",

  /* ---- A fixed-layout book: the comic surface ---------------------------- */

  "comic.opening": "Архив открывается.",
  "comic.failed": "Архив не открылся.",
  "comic.empty": "В этом архиве нет страниц.",
  "comic.pageAlt": "Страница {page}",
  "comic.pageFailed": "Страница {page} не распаковалась.",
  "comic.unpacking": "Распаковывается страница {page}.",
  "comic.lastPage": "последняя страница",
  "comic.lastPages": "последние страницы",
  "comic.pagesLeft": {
    one: "осталась {count} страница",
    few: "осталось {count} страницы",
    many: "осталось {count} страниц",
    other: "осталось {count} страницы",
  },

  /* ---- The page a fixed-layout book is open at --------------------------- */

  "page.number": "Номер страницы",
  "page.ofTotal": "Страница {page} из {pages}",
  /* The two halves of the same line, with the field the reader types a page
   * into standing between them. */
  "page.before": "Страница",
  "page.after": "из {pages}",
};

export default ru;
