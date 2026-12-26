use crate::body::WeighIn;
use crate::errors::Refusal;
use crate::time::{Day, EpochMillis};

pub fn refuse_weigh_in_ahead(weigh_in: &WeighIn, now: EpochMillis) -> Result<(), Refusal> {
    let latest = Day::utc(now.after(WeighIn::AHEAD));
    if weigh_in.day() > latest {
        return Err(Refusal::WeighInAhead {
            day: weigh_in.day(),
            latest,
        });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::BodyWeight;

    #[test]
    fn a_weigh_in_is_dated_up_to_tomorrow_by_utc() {
        let now = EpochMillis::new(1_798_761_599_999);
        let weigh_in =
            |day: &str| WeighIn::new(Day::new(day).unwrap(), BodyWeight::new(80.0).unwrap(), now);

        assert_eq!(refuse_weigh_in_ahead(&weigh_in("2027-01-01"), now), Ok(()));

        let refusal = refuse_weigh_in_ahead(&weigh_in("2027-01-02"), now).unwrap_err();
        assert_eq!(refusal.code(), "bad-instant");
        assert_eq!(
            refusal.to_string(),
            "a weigh-in is dated up to 2027-01-01, and 2027-01-02 is after it"
        );
    }
}
