#!/usr/bin/env python3
import datetime
import json
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent
HOUR = 3600000
DAY = 24 * HOUR


def at(year, month, day, hour=0):
    return int(datetime.datetime(year, month, day, hour, tzinfo=datetime.timezone.utc).timestamp() * 1000)


def span(start, end):
    return {'start': start, 'end': end}


def nanos(usd):
    whole, _, fraction = usd.partition('.')
    return int(whole) * 1000000000 + int(fraction.ljust(9, '0'))


def usd(amount):
    whole, fraction = divmod(amount, 1000000000)
    return str(whole) if fraction == 0 else f'{whole}.{fraction:09d}'.rstrip('0')


def expiry(grant):
    end = grant['period']['end']
    return end if grant['closedAt'] is None else min(end, grant['closedAt'])


def eligible(grants, instant):
    held = [grant for grant in grants if grant['period']['start'] <= instant < expiry(grant)]
    return sorted(held, key=lambda grant: (expiry(grant), grant['period']['start'], grant['reference'].encode()))


def remaining(grant):
    return max(0, nanos(grant['amount']) - nanos(grant['spent']) - nanos(grant['held']))


def draw(grants, instant, reservation):
    left, legs = nanos(reservation), []
    for grant in eligible(grants, instant):
        amount = min(remaining(grant), left)
        if amount == 0 and left > 0:
            continue
        legs.append(dict(reference=grant['reference'], amount=usd(amount)))
        left -= amount
        if left == 0:
            return legs
    return None


def allowance(grants, instant):
    held = eligible(grants, instant)
    if not held:
        return None
    limit = sum(nanos(grant['amount']) for grant in held)
    used = sum(nanos(grant['spent']) for grant in held)
    reserved = sum(nanos(grant['held']) for grant in held)
    left = sum(remaining(grant) for grant in held)
    resetting = next((grant for grant in held if grant['source'] == 'subscription'), held[0])
    return {
        'tier': 'one',
        'period': 'billing_period' if resetting['source'] == 'subscription' else 'calendar_month_utc',
        'limit': usd(limit), 'used': usd(used), 'reserved': usd(reserved), 'remaining': usd(left),
        'resetsAt': expiry(resetting),
        'budgetResetsAt': expiry(resetting) if left == 0 else None,
        'code': 'subject_exhausted' if left == 0 else 'ok',
    }


class Ledger:
    def __init__(self, stored):
        self.grants = {row['reference']: dict(row, period=dict(row['period'])) for row in stored}

    def fund(self, reference, account, period):
        grant = self.grants.get(reference)
        if grant is None:
            self.grants[reference] = dict(reference=reference, accountId=account, requestedStart=period['start'], period=dict(period), closedAt=None)
            return 'ok'
        if grant['accountId'] != account:
            return 'conflict'
        if grant['requestedStart'] is not None:
            return 'replay' if grant['period'] == period else 'conflict'
        if period['end'] == grant['period']['end'] and period['start'] <= grant['period']['start']:
            grant['requestedStart'] = period['start']
            grant['period']['start'] = period['start']
            return 'replay'
        return 'conflict'

    def close(self, reference, closed_at):
        grant = self.grants.get(reference)
        if grant is None:
            return 'not_found'
        grant['closedAt'] = closed_at if grant['closedAt'] is None else min(grant['closedAt'], closed_at)
        return 'ok'

    def reopen(self, reference):
        grant = self.grants.get(reference)
        if grant is None:
            return 'not_found'
        grant['closedAt'] = None
        return 'ok'

    def stored(self):
        return sorted(self.grants.values(), key=lambda grant: (grant['accountId'].encode(), grant['reference'].encode()))


def generate():
    november, december, january = at(2026, 11, 1), at(2026, 12, 1), at(2027, 1, 1)
    november_15, december_15 = at(2026, 11, 15), at(2026, 12, 15)
    charged, refunded = at(2026, 11, 30, 20), at(2026, 11, 30, 22)
    renewal_end = at(2026, 12, 30, 20)
    cases = []

    def grant(reference, start, end, closed_at=None, spent='0', held='0', amount='7', source='subscription'):
        return dict(reference=reference, source=source, period=span(start, end), closedAt=closed_at, amount=amount, spent=spent, held=held)

    def case(name, instant, reservation, grants):
        cases.append(dict(name=name, at=instant, grants=grants, reservation=reservation, draws=draw(grants, instant, reservation), allowance=allowance(grants, instant)))

    case('two_overlapping_monthlies_the_soonest_expiring_has_room', november + 20 * DAY, '0.5',
         [grant('second', november_15, december_15), grant('first', november, december, spent='2')])
    case('the_soonest_expiring_gives_what_it_has_left_and_the_next_the_rest', november + 20 * DAY, '0.5',
         [grant('second', november_15, december_15, spent='1'), grant('first', november, december, spent='6.6', held='0.2')])
    case('a_reservation_equal_to_what_is_left_fits', november + 20 * DAY, '0.5',
         [grant('second', november_15, december_15), grant('first', november, december, spent='6', held='0.5')])
    case('three_grants_the_two_soonest_hold_it', november + 20 * DAY, '0.25',
         [grant('yearly', at(2026, 3, 1), at(2027, 3, 1), amount='80', spent='12'), grant('second', november_15, december_15, spent='6.7'),
          grant('first', november, december, spent='6.9')])
    case('three_grants_spill_through_all_three', november + 20 * DAY, '0.5',
         [grant('yearly', at(2026, 3, 1), at(2027, 3, 1), amount='80', spent='12'), grant('second', november_15, december_15, spent='6.7'),
          grant('first', november, december, spent='6.9')])
    two_short = [grant('first', november, december, spent='6.7'), grant('second', november_15, december_15, spent='6.6')]
    case('neither_holds_it_alone_and_both_together_do', november + 20 * DAY, '0.49', two_short)
    case('what_both_have_left_together_fits_exactly', november + 20 * DAY, '0.7', two_short)
    case('a_reservation_past_what_both_have_left_is_refused', november + 20 * DAY, '0.700000001', two_short)
    case('every_grant_spent', november + 20 * DAY, '0.000000001',
         [grant('first', november, december, spent='7'), grant('second', november_15, december_15, spent='6.5', held='0.5')])
    case('a_grant_past_its_amount_hides_no_room_another_has', november + 20 * DAY, '0.25',
         [grant('first', november, december, spent='7.5'), grant('second', november_15, december_15, spent='6.6')])
    case('a_grant_past_its_amount_hides_none_of_the_room_the_others_share', november + 20 * DAY, '0.5',
         [grant('first', november, december, spent='7.5'), grant('second', november_15, december_15, spent='6.7'),
          grant('yearly', at(2026, 3, 1), at(2027, 3, 1), amount='80', spent='79.8')])
    case('equal_expiries_go_by_start', november + 20 * DAY, '0.5',
         [grant('a-starts-later', november + 9 * DAY, december), grant('b-starts-earlier', november, december)])
    case('equal_expiries_and_starts_go_by_reference_bytes', november + 20 * DAY, '0.5',
         [grant('a', november, december), grant('B', november, december)])
    case('a_closed_grant_is_not_drawn_on_after_its_close', november + 20 * DAY, '0.5',
         [grant('first', november, december, closed_at=november + 10 * DAY), grant('second', november_15, december_15, spent='3')])
    closing_pair = [grant('first', november, december, closed_at=november + 20 * DAY), grant('second', november_15, december_15, spent='3')]
    case('a_millisecond_before_the_close', november + 20 * DAY - 1, '0.5', closing_pair)
    case('at_the_close', november + 20 * DAY, '0.5', closing_pair)
    case('a_close_after_the_period_end_keeps_the_end', november + 20 * DAY, '0.5',
         [grant('second', november_15, december_15), grant('first', november, december, closed_at=january)])
    case('a_close_brings_a_longer_grant_forward', november + 20 * DAY, '0.5',
         [grant('second', november_15, december_15), grant('yearly', at(2026, 3, 1), at(2027, 3, 1), closed_at=november + 25 * DAY, amount='80')])
    case('the_refund_reversed', november + 20 * DAY, '0.5',
         [grant('second', november_15, december_15), grant('yearly', at(2026, 3, 1), at(2027, 3, 1), amount='80')])
    case('an_owner_grant_expiring_first_beside_a_subscription', december_15, '0.5',
         [grant('subscription', december + 9 * DAY, january + 9 * DAY), grant('owner', december, january, source='owner', spent='1')])
    case('an_owner_grant_beside_a_subscription_both_spent', december + 19 * DAY, '0.5',
         [grant('subscription', december + 9 * DAY, january + 9 * DAY, spent='7'), grant('owner', december, january, source='owner', spent='7')])
    case('a_subscription_expiring_first_beside_an_owner_grant', december_15, '0.5',
         [grant('owner', december, january, source='owner'), grant('subscription', november + 19 * DAY, december + 19 * DAY, spent='1')])
    renewal_pair = [grant('renewal', charged, renewal_end), grant('november', november, december, spent='5')]
    for name, instant in [
        ('a_millisecond_before_the_renewal_starts', charged - 1), ('at_the_renewal_start', charged),
        ('a_millisecond_after_the_renewal_starts', charged + 1), ('a_millisecond_before_the_earlier_expires', december - 1),
        ('at_the_earlier_expiry', december), ('a_millisecond_after_the_earlier_expires', december + 1),
        ('a_millisecond_before_the_last_expires', renewal_end - 1), ('at_the_last_expiry', renewal_end),
    ]:
        case(name, instant, '0.5', renewal_pair)
    legacy = [grant('november', november, december, closed_at=refunded, spent='5')]
    case('a_row_stored_before_the_migration_before_its_replay', refunded + HOUR, '0.5', legacy + [grant('renewal', december, renewal_end)])
    case('a_row_stored_before_the_migration_after_its_replay', refunded + HOUR, '0.5', legacy + [grant('renewal', charged, renewal_end)])

    sequences = []

    def sequence(name, operations, stored=()):
        ledger = Ledger(stored)
        steps = []
        for operation in operations:
            kind, reference = operation[0], operation[1]
            if kind == 'fund':
                account, start, end = operation[2:]
                answer = ledger.fund(reference, account, span(start, end))
                steps.append(dict(operation='fund', reference=reference, accountId=account, period=span(start, end), answer=answer))
            elif kind == 'close':
                answer = ledger.close(reference, operation[2])
                steps.append(dict(operation='close', reference=reference, closedAt=operation[2], answer=answer))
            else:
                answer = ledger.reopen(reference)
                steps.append(dict(operation='reopen', reference=reference, answer=answer))
        sequences.append(dict(name=name, stored=list(stored), operations=steps, grants=ledger.stored()))

    paid = 'account-vector'
    sequence('overlapping_subscriptions_are_each_funded_as_sent', [
        ('fund', 'november', paid, november, december),
        ('fund', 'second', paid, november_15, december_15),
        ('fund', 'yearly', paid, at(2026, 3, 1), at(2027, 3, 1)),
        ('fund', 'second', paid, november_15, december_15),
    ])
    sequence('a_reference_answers_only_for_its_first_account_and_period', [
        ('fund', 'november', paid, november, december),
        ('fund', 'november', paid, november, december),
        ('fund', 'november', paid, november + 1, december),
        ('fund', 'november', paid, november - 1, december),
        ('fund', 'november', paid, november, december + 1),
        ('fund', 'november', 'account-other', november, december),
    ])
    sequence('a_close_keeps_the_earliest_instant_and_a_reopen_clears_it', [
        ('fund', 'november', paid, november, december),
        ('close', 'november', november + 20 * DAY),
        ('close', 'november', november + 25 * DAY),
        ('close', 'november', november + 10 * DAY),
        ('close', 'unknown', november + 10 * DAY),
        ('reopen', 'unknown'),
        ('reopen', 'november'),
        ('close', 'november', january),
        ('close', 'november', january + 10 * DAY),
    ])
    sequence('both_refunds_reversed', [
        ('fund', 'november', paid, november, december),
        ('fund', 'renewal', paid, charged, renewal_end),
        ('close', 'november', refunded),
        ('close', 'renewal', charged + HOUR),
        ('reopen', 'renewal'),
        ('fund', 'november', paid, november, december),
        ('reopen', 'november'),
    ])
    sequence('a_row_stored_before_the_migration_replays_once_and_takes_the_start_sent', [
        ('fund', 'renewal', paid, charged, renewal_end),
        ('fund', 'renewal', paid, charged, renewal_end),
        ('fund', 'renewal', paid, charged - HOUR, renewal_end),
        ('fund', 'second', paid, november_15 + HOUR, december_15),
        ('fund', 'second', paid, november_15, december_15 + 1),
        ('fund', 'second', 'account-other', november_15, december_15),
        ('fund', 'second', paid, november_15, december_15),
        ('close', 'november', refunded),
        ('reopen', 'november'),
    ], stored=[
        dict(reference='november', accountId=paid, requestedStart=None, period=span(november, december), closedAt=None),
        dict(reference='renewal', accountId=paid, requestedStart=None, period=span(december, renewal_end), closedAt=None),
        dict(reference='second', accountId=paid, requestedStart=None, period=span(november_15, december_15), closedAt=None),
    ])
    return dict(cases=cases, sequences=sequences)


content = json.dumps(generate(), indent=2) + '\n'
path = ROOT / 'allocation.json'
if __name__ == '__main__':
    if '--check' in sys.argv:
        if path.read_text() != content:
            raise SystemExit('grant allocation vectors differ; regenerate with generate.py')
    else:
        path.write_text(content)
