// What a person tells us of an answer that they report: their own words, their question and the answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnswerReport {
    words: String,
    question: String,
    has_photo: bool,
    answer: String,
}

impl AnswerReport {
    // As much as our service takes of one.
    const MOST_BYTES: usize = 32 * 1024;
    const PHOTO: &str = "\n[A photo went with the question. It is not in this report.]";
    const CUT: &str = "\n[The answer goes on. The phone cut it here.]";

    pub fn new(words: &str, question: &str, has_photo: bool, answer: &str) -> AnswerReport {
        AnswerReport {
            words: words.trim().to_owned(),
            question: question.to_owned(),
            has_photo,
            answer: answer.to_owned(),
        }
    }

    // All of it as one text. What a person wrote is whole in it, and of a long answer it takes as much as there is room for.
    pub fn text(&self) -> String {
        let words = match self.words.as_str() {
            "" => String::new(),
            words => format!("What is wrong:\n{words}\n\n"),
        };
        let photo = if self.has_photo {
            AnswerReport::PHOTO
        } else {
            ""
        };
        let asked = format!("{words}Question:\n{}{photo}\n\nAnswer:\n", self.question);

        if asked.len() + self.answer.len() <= AnswerReport::MOST_BYTES {
            return format!("{asked}{}", self.answer);
        }

        let room = AnswerReport::MOST_BYTES.saturating_sub(asked.len() + AnswerReport::CUT.len());
        let kept = &self.answer[..self.answer.floor_char_boundary(room)];
        format!("{asked}{kept}{}", AnswerReport::CUT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_holds_the_words_the_question_and_the_answer_and_says_what_it_leaves_out() {
        let report = AnswerReport::new(" It adds up wrong.\n", "Big question", true, "Big answer");
        let text = "What is wrong:\nIt adds up wrong.\n\nQuestion:\nBig question\n[A photo went with the question. It is not in this report.]\n\nAnswer:\nBig answer";
        assert_eq!(report.text(), text);

        let wordless = AnswerReport::new(" ", "Big question", false, "Big answer");
        let text = "Question:\nBig question\n\nAnswer:\nBig answer";
        assert_eq!(wordless.text(), text);
    }

    #[test]
    fn only_the_answer_of_a_long_report_is_cut_between_letters() {
        let words = "w".repeat(6_000);
        let question = "q".repeat(8_000);
        let report = |answer: &str| AnswerReport::new(&words, &question, false, answer).text();
        let asked = format!("What is wrong:\n{words}\n\nQuestion:\n{question}\n\nAnswer:\n");

        let room = 32_768 - asked.len();
        let whole = "a".repeat(room);
        assert_eq!(report(&whole), format!("{asked}{whole}"));

        let cut = "\n[The answer goes on. The phone cut it here.]";
        let letters = (room - cut.len()) / "é".len();
        let long = report(&"é".repeat(room));
        assert_eq!(long, format!("{asked}{}{cut}", "é".repeat(letters)));
        assert!((32_766..=32_768).contains(&long.len()), "{}", long.len());
    }
}
