import React, { useState } from 'react';
import { ArrowUpRight } from 'lucide-react';
import { DotChart } from '../../../design-system/index.js';
import { t } from '../i18n/index.js';
import { fmt, recordHref, setLoadLabel, shortDayLabel } from '../log.js';
import { weightUnit } from '../units.js';
import { useDomainRead } from '../useDomainRead.js';
import { TrainingHistory } from '../domain/trainingHistory.js';
import { bestByReps, estimateValue, joinsSessions, movementProgress, POINT_PITCH_PT, progressDateLabel, progressCards, SCRUB_HOLD_MS, sessionGapLabel } from './progress.js';
import './progress.css';
import { FORMAT_LOCALE } from '../../../platform/i18n/index.js';

const ESTIMATE = new Intl.NumberFormat(FORMAT_LOCALE, { minimumFractionDigits: 1, maximumFractionDigits: 1, useGrouping: false });

function axisLabel(value) {
  const rounded = Math.round(value * 10) / 10;
  return String(Number.isFinite(rounded) ? rounded : value);
}

export function ProgressCards({ log, from = { screen: 'log' }, readOnly = false, unit = weightUnit() }) {
  const progress = log.progress;
  if (!progress || progress.phase === 'loading') return null;
  const cards = progressCards(progress.data, log.catalog, Date.now(), unit);
  const Card = readOnly ? 'article' : 'a';
  return (
    <section className="gym-progress" aria-label={t('gym.progress.byMovement')}>
      <div className="gym-progress-grid">
        {cards.map((card) => {
          const lines = [card.latestLine, card.bestLine, card.heaviestLine, card.mostRepsLine, card.sparseLine].filter(Boolean).join('. ');
          return <Card className="gym-progress-card" key={card.exerciseId} href={readOnly ? undefined : recordHref(card.exerciseId, from)}
            aria-label={readOnly ? t('gym.progress.cardLabel', { name: card.name, lines }) : t('gym.progress.cardLabelDoor', { name: card.name, lines })}>
            <h3>{card.name}{!readOnly && <img src={new URL('../logbook/assets/record-door.svg', import.meta.url).href} width="12" height="12" alt="" />}</h3>
            {card.chartReady ? <>
              <DotChart points={card.points} domain={card.domain} joins={joinsSessions} gapLabel={sessionGapLabel} formatValue={axisLabel} formatDate={shortDayLabel} height={90} axisFontSize={13} compact ariaLabel={card.windowLabel} />
              <p className="gym-progress-window">{card.windowLabel}</p>
              <p className={card.latest?.sessionId === card.best?.sessionId ? 'is-record' : undefined}>{card.latestLine}</p>
              <p>{card.heaviestLine}</p>
              {card.latest?.sessionId !== card.best?.sessionId && <p className="is-record">{card.bestLine}</p>}
            </> : <>
              {card.assisted && card.mostRepsLine && <p>{card.mostRepsLine}</p>}
              {card.assisted && card.signedLoadLine && <p>{card.signedLoadLine}</p>}
              {card.sparseBest && <p className="gym-progress-sparse">{card.sparseBest}</p>}
              <p className="gym-progress-count">{card.sparseLine}</p>
              {!card.best && !card.assisted && card.heaviestLine && <p>{card.heaviestLine}</p>}
            </>}
          </Card>;
        })}
      </div>
    </section>
  );
}

export function MovementChart({ id, log, equipment, sets = null }) {
  const [window, setWindow] = useState('12');
  const progress = log.progress;
  if (!progress || progress.phase === 'loading') return <p className="gym-quiet">{t('gym.progress.opening')}</p>;
  const model = movementProgress(progress.data, id, { window, equipment });
  const dateLabel = (at) => progressDateLabel(at, model.showYears);
  return <section className="gym-movement-progress">
    <div className="gym-window" aria-label={t('gym.progress.chartWindow')}>
      {[['12', t('gym.progress.twelveWeeks')], ['all', t('gym.progress.all')]].map(([value, label]) => <button type="button" key={value} aria-pressed={window === value} onClick={() => setWindow(value)}>{label}</button>)}
    </div>
    {model.points.length ? <>
      <section className="gym-record-chart" aria-label={t('gym.progress.estimatedStrength')}>
        <h2>{t('gym.progress.e1rmPerSession')}</h2>
        <DotChart points={model.points} domain={model.domain} joins={joinsSessions} gapLabel={(from, to) => t('gym.progress.gapCapital', { from: dateLabel(from.at), to: dateLabel(to.at) })} formatValue={axisLabel} formatDate={dateLabel} ariaLabel={model.windowLabel} axisFontSize={13} interactive minimal pointPitch={POINT_PITCH_PT} holdMs={SCRUB_HOLD_MS} />
        <p>{t('gym.log.sessionCount', { count: model.points.length })}</p><p className="gym-chart-disclosure">{t('gym.progress.disclosure')}</p>
      </section>
      <p className="gym-record-latest">{t('gym.progress.latestLine', { estimate: estimateValue(model.latest.estimate.e1rm), unit: weightUnit(), set: setLoadLabel(model.latest.estimate) })}</p>
      {model.best && <p className="gym-record-best">{model.latest.sessionId !== model.best.sessionId && model.latest.estimate.e1rm === model.best.estimate.e1rm
        ? t('gym.progress.bestMatched', { estimate: estimateValue(model.best.estimate.e1rm), unit: weightUnit(), date: dateLabel(model.best.at), matched: dateLabel(model.latest.at) })
        : t('gym.progress.bestLine', { estimate: estimateValue(model.best.estimate.e1rm), unit: weightUnit(), date: dateLabel(model.best.at) })}</p>}
      {sets && <BestByReps rows={bestByReps(sets, model.domain.from)} dateLabel={dateLabel} />}
      {!sets && <table className="gym-record-series"><thead><tr><th>{t('gym.progress.date')}</th><th>{t('gym.progress.topSet', { unit: weightUnit() })}</th><th>{t('gym.progress.e1rm')}</th></tr></thead><tbody>{model.sessions.filter((session) => session.estimate).map((session) => {
        const estimate = estimateValue(session.estimate.e1rm);
        return <tr key={session.sessionId}><td>{dateLabel(session.at)}</td><td><span className="gym-record-set"><span>{fmt(session.estimate.weightKg)}</span><span>×</span><span>{session.estimate.reps}</span></span></td><td className={session.sessionId === model.best?.sessionId ? 'is-record' : undefined}>{estimate === '—' ? estimate : ESTIMATE.format(Number(estimate))}</td></tr>;
      })}</tbody></table>}
    </> : <section className="gym-record-chart">
      {model.assisted && model.mostRepsLine && <p className="gym-record-latest">{model.mostRepsLine}</p>}
      {model.assisted && model.signedLoadLine && <p className="gym-record-latest">{model.signedLoadLine}</p>}
      {!model.assisted && model.heaviestLine && <p className="gym-record-latest">{model.heaviestLine}</p>}
      <p>{model.sparseLine}</p>
      {!model.assisted && model.estimateAbsenceKnown && <p>{t('gym.progress.noEstimate')}</p>}
    </section>}
  </section>;
}

// The heaviest load at each rep count, from the sessions the chart shows.
function BestByReps({ rows, dateLabel }) {
  if (!rows.length) return null;
  return <section className="gym-best-by-reps" aria-label={t('gym.progress.bestByReps')}>
    <h3>{t('gym.progress.bestByReps')}</h3>
    <table><thead><tr><th>{t('gym.progress.reps')}</th><th>{t('gym.progress.load')}</th><th>{t('gym.progress.date')}</th></tr></thead>
      <tbody>{rows.map((row) => <tr key={row.reps}><td>{row.reps}</td><td>{fmt(row.weightKg)}</td><td>{dateLabel(row.at)}</td></tr>)}</tbody></table>
  </section>;
}

// The rail beside the log under its Movement filter: the movement, its record behind Record ↗, and its estimate chart with
// Best by reps, from every set of it the log holds.
export function MovementRail({ id, log, name, from }) {
  const equipment = log.catalog.find((exercise) => exercise.id === id)?.equipment;
  const sets = useDomainRead((read) => {
    const history = new TrainingHistory(read);
    return history.finished.flatMap((session) => history.log.setsFor(session.id).filter((set) => set.exerciseId.record === id)
      .map((set) => ({ weightKg: set.weightKg, reps: set.reps, at: session.startedAt.ms })));
  }, [id]);
  return <section className="gym-movement-rail" aria-label={name}>
    <header><h2 className="gym-section-title">{name}</h2>
      <a className="gym-movement-rail-record" href={recordHref(id, from)}>{t('gym.progress.record')}<ArrowUpRight size={14} aria-hidden="true" /></a></header>
    <MovementChart id={id} log={log} equipment={equipment} sets={sets.data ?? []} />
  </section>;
}

// A movement's trend in a line: its plotted estimates scaled into the card.
function Sparkline({ points }) {
  if (points.length < 2) return null;
  const values = points.map((point) => point.value);
  const low = Math.min(...values), high = Math.max(...values);
  const span = high - low || 1;
  const path = points.map((point, index) => `${(index / (points.length - 1)) * 60 + 2},${22 - ((point.value - low) / span) * 20}`).join(' ');
  return <svg className="gym-sparkline" viewBox="0 0 64 24" width="64" height="24" aria-hidden="true"><polyline points={path} fill="none" /></svg>;
}

// Progress where the rail does not fit: a strip of compact cards above the table that scrolls sideways, each movement's
// latest estimate (pr-ink when it is the movement's best) or, with none, its most reps. `only` narrows it to one movement.
export function CompactCards({ log, from, readOnly = false, only = null, unit = weightUnit() }) {
  const progress = log.progress;
  if (!progress || progress.phase === 'loading') return null;
  const cards = progressCards(progress.data, log.catalog, Date.now(), unit).filter((card) => !only || card.exerciseId === only);
  if (!cards.length) return null;
  const Card = readOnly ? 'article' : 'a';
  return <section className="gym-progress-strip" aria-label={t('gym.progress.byMovement')}>
    {cards.map((card) => {
      const record = card.latest && card.latest.sessionId === card.best?.sessionId;
      const figure = card.latest ? estimateValue(card.latest.estimate.e1rm, unit)
        : card.mostRepsLine ? t('gym.progress.repsFigure', { reps: card.sessions.reduce((most, session) => Math.max(most, session.mostReps?.reps ?? 0), 0) }) : null;
      return <Card className="gym-progress-chip" key={card.exerciseId} href={readOnly ? undefined : recordHref(card.exerciseId, from)}>
        <span className="gym-progress-chip-name">{card.name}</span>
        {figure && <strong className={record ? 'is-record' : undefined}>{figure}</strong>}
        <Sparkline points={card.points} />
      </Card>;
    })}
  </section>;
}
