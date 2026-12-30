use sync_core::id::AccountId;
use sync_core::json::{Json, ObjectBuilder};

use crate::account_change::change::{AccountChange, Question, SignOutAnswer};
use crate::account_change::stores::StoreName;
use crate::model::counted::Counted;

// What a person answered as their account leaves several stores, which a host keeps on the device from before the first store leaves until the last did. The question stood as it was made, so a process that finds it goes on as the person answered, and asks nobody. It holds an account, an answer, and by each store the names its work was counted by: nothing a person wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnsweredSignOut {
    account: AccountId,
    answer: SignOutAnswer,
    counted: Vec<(StoreName, Counted)>,
}

impl AnsweredSignOut {
    // The stores the question was put for, each with the work it counted there.
    pub fn new(
        account: AccountId,
        answer: SignOutAnswer,
        counted: Vec<(StoreName, Counted)>,
    ) -> Self {
        Self {
            account,
            answer,
            counted,
        }
    }

    // The form a host keeps, read back; none where any of it does not say what it should.
    pub fn decode(kept: &Json) -> Option<Self> {
        let names = ["account", "answer", "counted"];
        let kept = kept.as_object().filter(|kept| kept.holds_only(&names))?;
        let account = AccountId::new(kept.get("account")?.as_str()?).ok()?;
        let answer = match kept.get("answer")?.as_str()? {
            "keep" => SignOutAnswer::Keep,
            "discard" => SignOutAnswer::Discard,
            _ => return None,
        };

        let counted = kept.get("counted")?.as_array()?.iter().map(|counted| {
            let counted = counted.as_object();
            let counted = counted.filter(|counted| counted.holds_only(&["store", "work"]))?;
            let store = StoreName::new(counted.get("store")?.as_str()?);
            Some((store, Counted::decode(counted.get("work")?)?))
        });
        let counted = counted.collect::<Option<Vec<(StoreName, Counted)>>>()?;

        Some(Self::new(account, answer, counted))
    }

    pub fn to_json(&self) -> Json {
        let answer = match self.answer {
            SignOutAnswer::Keep => "keep",
            SignOutAnswer::Discard => "discard",
        };
        let counted = self.counted.iter().map(|(store, work)| {
            let counted = ObjectBuilder::new().str("store", store.as_str());
            counted.json("work", work.to_json()).object()
        });

        let kept = ObjectBuilder::new().str("account", self.account.as_str());
        let kept = kept.str("answer", answer);
        kept.json("counted", Json::Array(counted.collect())).object()
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    // What the question counted in each store it was put for, which a Discard there hands back.
    pub fn counted(&self) -> &[(StoreName, Counted)] {
        &self.counted
    }

    // The change a host asks with until nothing is left to do.
    pub fn change(&self) -> AccountChange {
        let asked = self.counted.iter().map(|(store, _)| store.clone());
        let question = Question::answered(asked.collect()).standing();

        AccountChange::SignOut {
            account: self.account.clone(),
            answered: Some((question, self.answer)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_answer_is_read_only_where_all_of_it_says_what_it_should() {
        let kept = r#"{"account":"John Doe","answer":"discard","counted":[{"store":"journal","work":["g1/0"]}]}"#;
        let work = Counted::new(vec!["g1/0".into()]);
        let answered = AnsweredSignOut::new(
            AccountId::new("John Doe").unwrap(),
            SignOutAnswer::Discard,
            vec![(StoreName::new("journal"), work)],
        );

        let read = |kept: &str| AnsweredSignOut::decode(&Json::parse(kept.as_bytes()).unwrap());
        assert_eq!(read(kept), Some(answered));

        let changed = [
            (
                r#""account":"John Doe""#,
                r#""account":"John Doe","asked":1"#,
            ),
            (r#""answer":"discard""#, r#""answer":"forget""#),
            (r#""store":"journal""#, r#""store":"journal","asked":1"#),
            (r#"["g1/0"]"#, r#"["g1/0",1]"#),
            (r#"["g1/0"]"#, "null"),
        ];
        let changed = changed.map(|(from, to)| read(&kept.replace(from, to)));
        assert_eq!(changed, [None, None, None, None, None]);
    }
}
