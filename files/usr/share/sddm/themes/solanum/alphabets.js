.pragma library

const alphabets = [
  ["", ""], ["\u0370", "Greek"], ["\u0400", "Cyrillic"], ["\u0530", "Armenian"], ["\u0590", "Hebrew"],
  ["\u0600", "Arabic"], ["\u0700", "Syriac"], ["\u0750", "Arabic"], ["\u0780", "Thaana"], ["\u07C0", "N'Ko"],
  ["\u0800", "Arabic"], ["\u0900", "Devanagari"], ["\u0980", "Bengali"], ["\u0A00", "Gurmukhi"], ["\u0A80", "Gujarati"],
  ["\u0B00", "Odia"], ["\u0B80", "Tamil"], ["\u0C00", "Telugu"], ["\u0C80", "Kannada"], ["\u0D00", "Malayalam"],
  ["\u0D80", "Sinhala"], ["\u0E00", "Thai"], ["\u0E80", "Lao"], ["\u0F00", "Tibetan"], ["\u1000", "Burmese"],
  ["\u10A0", "Georgian"], ["\u1200", "Ethiopic"], ["\u1780", "Khmer"], ["\u1E00", ""], ["\u1F00", "Greek"],
  ["\u2000", ""], ["\u2D30", "Tifinagh"], ["\u2E00", ""], ["\uFB50", "Arabic"], ["\uFF00", ""]
];

function named(letter) {
  return alphabets.filter(alphabet => alphabet[0] <= letter).pop()[1];
}
