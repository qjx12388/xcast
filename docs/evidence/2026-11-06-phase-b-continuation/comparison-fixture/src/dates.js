
import React from 'react';
import {Action, ActionPanel, Form, LocalStorage} from '@raycast/api';

const DATE = '2026-11-02';
const DATE_TIME = '2026-11-02 14:30:00';
const MIN = new Date('2026-11-01T00:00:00');
const MAX = new Date('2026-11-03T23:59:59');
const pad = value => String(value).padStart(2, '0');
const localDate = value => `${value.getFullYear()}-${pad(value.getMonth() + 1)}-${pad(value.getDate())}`;
const localDateTime = value => `${localDate(value)} ${pad(value.getHours())}:${pad(value.getMinutes())}:${pad(value.getSeconds())}`;

export default function Command() {
  const [date, setDate] = React.useState(DATE);
  const [dateTime, setDateTime] = React.useState(DATE_TIME);
  const [picked, setPicked] = React.useState('none');
  const [dateChanges, setDateChanges] = React.useState(0);
  const [dateTimeChanges, setDateTimeChanges] = React.useState(0);
  const [pickedChanges, setPickedChanges] = React.useState(0);
  React.useEffect(() => {
    void LocalStorage.setItem('state', JSON.stringify({date, dateTime, picked, dateChanges, dateTimeChanges, pickedChanges}));
  }, [date, dateTime, picked, dateChanges, dateTimeChanges, pickedChanges]);
  const actions = React.createElement(ActionPanel, null,
    React.createElement(Action.PickDate, {title: 'Pick Action Date', type: Form.DatePicker.Type.Date,
      min: new Date('2026-11-02T00:00:00'), max: new Date('2026-11-02T00:00:00'),
      onChange: value => { setPicked(localDate(value)); setPickedChanges(n => n + 1); }}));
  return React.createElement(Form, {actions},
    React.createElement(Form.DatePicker, {id: 'date', title: 'Date', type: Form.DatePicker.Type.Date,
      value: new Date(`${date}T00:00:00`), min: MIN, max: MAX,
      onChange: value => { setDate(localDate(value)); setDateChanges(n => n + 1); }}),
    React.createElement(Form.DatePicker, {id: 'dateTime', title: 'Date Time', type: Form.DatePicker.Type.DateTime,
      value: new Date(dateTime.replace(' ', 'T')), min: MIN, max: MAX,
      onChange: value => { setDateTime(localDateTime(value)); setDateTimeChanges(n => n + 1); }}),
    React.createElement(Form.Description, {text: 'DATE PICKER READY'}));
}
