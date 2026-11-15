#!/usr/bin/env python3
"""Exercise Root Search on macOS with isolated data and an owned application fixture."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[2]
OUT = Path(sys.argv[1]).resolve()
OUT.mkdir(parents=True, exist_ok=True)
BINARY = Path(os.environ.get('XCAST_ACCEPTANCE_BINARY', ROOT / 'target/release/xcast-desktop')).resolve(strict=True)
CASES = [('length', '1 mi to km', '1.609344 km'), ('mass', '2 lb to kg', '0.90718474 kg'),
         ('volume', '1 us-gal to ml', '3,785.411784 mL'), ('temperature', '32 F to C', '0 °C'),
         ('arithmetic', '2 + 3 * 4', '14'),
         ('real-division', '1/8', '0.125'), ('real-division-odd', '5/2', '2.5'),
         ('power-chain', '2^3^2', '512'), ('power-grouped', '(2^3)^2', '64'),
         ('power-negative', '-2^2', '-4'), ('power-reciprocal', '2^-2', '0.25'),
         ('power-fractional', '2^0.5', '1.4142135624'),
         ('decimal-exact', '0.1+0.2', '0.3'),
         ('integer-exact', '9007199254740993+1', '9.0071992547P'),
         ('precision-intermediate', '(1.0000000000000001-1)*1e16', '1'),
         ('precision-function', 'abs((1.0000000000000001-1)*1e16)', '1'),
         ('precision-round-large', 'round(9007199254740993,0)', '9.0071992547P'),
         ('precision-floor', 'floor(1.99999999999999999)', '2'),
         ('precision-round-ten-up', 'round(1.23456789015,10)', '1.2345678902'),
         ('precision-round-ten-down', 'round(1.23456789014,10)', '1.2345678901'),
         ('precision-scientific', '1/30000000000', '3.3333333333e-11'),
         ('precision-small-boundary', '1e-28+0', '1e-28'),
         ('precision-small-underflow', '1e-29+0', '0'),
         ('precision-large-boundary', '79228162514264337593543950335+0', '7.9228162514e28'),
         ('precision-scientific-carry', '9.99999999996e-10+0', '1e-9'),
         ('precision-scientific-no-carry', '9.99999999994e-10+0', '9.9999999999e-10'),
         ('precision-scientific-carry-next', '9.99999999996e-9+0', '1e-8'),
         ('precision-suffix-carry', '999999999999999.9999+0', '1P'),
         ('precision-scientific-large-carry', '999999999999999999.9999+0', '1e18'),
         ('precision-boundary-round-down', '79228162514264337593543950335+0.4', '7.9228162514e28'),
         ('precision-trillion', '1e12+0', '1T'),
         ('precision-quadrillion', '1e15+0', '1P'),
         ('percentage-of', '52% of 900', '468'), ('discount', '20% off 80', '64'),
         ('tip', '15% tip on 80', '92'), ('vat', '20% vat in 120', '20'),
         ('decrease', '15% decrease from 813', '691.05'),
         ('ratio', '1/8 is what %', '12.5%'),
         ('ratio-expression', '(1+1)/8 is what %', '25%'),
         ('ratio-unit', '750 m as % of 3 km', '25%'),
         ('ratio-currency', '$2 is what % of $8', '25%'),
         ('ratio-grouping', '1e2/8 is what %', '1,250%'),
         ('money-tip-split', '15% tip on $80 split 3', '$30.67'),
         ('money-half', '$1.005 split 1', '$1.01'),
         ('money-final-round', '5% tip on $0.10 split 2', '$0.05'),
         ('money-negative', '-$1 split 8', '-$0.13'),
         ('money-exact', '$9007199254740993 split 1', '$9,007,199,254,740,993.00'),
         ('money-jpy', '100 JPY split 3', '¥33'),
         ('money-precedence', '10+5% tip on $80', '$94.00'),
         ('money-split-precedence', '25% off $60 split 3+2', '$16.50'),
         ('postfix-add', '200+10%', '220'),
         ('postfix-multiply', '200+10%*2', '200.2'),
         ('postfix-parentheses', '(200+10%)*2', '440'),
         ('postfix-chain', '200+10%+10%', '242'),
         ('postfix-subtract', '100+10%-2', '108'),
         ('postfix-money', '$200+10%', '$220.00'),
         ('postfix-type', '(10%)', '10%'),
         ('postfix-divide', '10%/2', '5%'),
         ('postfix-percent-product', '10%*2%', '0.2%'),
         ('postfix-percent-ratio', '10%/2%', '5'),
         ('postfix-percent-sum', '10%+2%', '12%'),
         ('postfix-of', '200+10% of 80', '17,600'),
         ('postfix-discount', '200+10% off 80', '272'),
         ('postfix-mixed-off', '2*10% off $80', '0.25%'),
         ('postfix-precision', '2*10% off 60', '0.3333333333%'),
         ('postfix-vat', '200+10% vat in 80', '207.2727272727'),
         ('numeric-phrase-amount', '10% of 2+3', '0.5'),
         ('function-sqrt', 'sqrt(4)', '2'), ('function-sqrt-nested', 'sqrt(1/4)', '0.5'),
         ('function-abs', 'abs(-3)', '3'), ('function-round', 'round(1.5)', '2'),
         ('function-floor', 'floor(1.9)', '1'), ('function-ceil', 'ceil(1.1)', '2'),
         ('function-sin', 'sin(0)', '0'), ('function-cos', 'cos(0)', '1'),
         ('function-log', 'log(100)', '2'), ('function-ln', 'ln(1)', '0'),
         ('function-min', 'min(1,2)', '1'), ('function-max', 'max(1,2)', '2'),
         ('function-sum', 'sum(1,2,3)', '6'), ('function-average', 'average(1,2,3)', '2'),
         ('hex-encode', '255 to hex', '0xFF'), ('hex-decode', '0xff to decimal', '255'),
         ('function-round-places', 'round(1.005,2)', '1.01'),
         ('function-round-negative-places', 'round(123.456,-1)', '120'),
         ('function-sum-expression', 'sum(1,2,3)*2', '12'),
         ('function-sin-radians', 'sin(90)', '0.8939966636'),
         ('function-gcd', 'gcd(48,18)', '6'),
         ('fidelity-temperature-ratio', '1 C as % of 1 F', '-5.8064516129%'),
         ('fidelity-cos-cardinal', 'cos(pi/2)', '0'),
         ('fidelity-sin-tiny', 'sin(1e-14)', '1e-14'),
         ('expanded-asin-add', '1+asin(1)', '2.5707963268 rad'),
         ('expanded-base-pi', '0x1+pi', '4.1415926536'),
         ('expanded-base-pi-sin', 'sin(0x1+pi)', '-0.8414709848'),
         ('expanded-asin-degrees', 'asin(0x1) to deg', '90°'),
         ('expanded-asin-decimal', 'asin(0x1) to decimal', '1.5707963268'),
         ('expanded-asin-hex', 'asin(0) to hex', '0x0'),
         ('expanded-tan', 'tan(1)', '1.5574077247'),
         ('expanded-asin', 'asin(1)', '1.5707963268 rad'),
         ('expanded-acos', 'acos(1)', '0 rad'),
         ('expanded-atan', 'atan(1)', '0.7853981634 rad'),
         ('expanded-sinh', 'sinh(1)', '1.1752011936'),
         ('expanded-cosh', 'cosh(1)', '1.5430806348'),
         ('expanded-tanh', 'tanh(1)', '0.761594156'),
         ('expanded-asinh', 'asinh(1)', '0.881373587'),
         ('expanded-acosh', 'acosh(1)', '0'),
         ('expanded-atanh', 'atanh(0.5)', '0.5493061443'),
         ('expanded-exp', 'exp(1)', '2.7182818285'),
         ('expanded-log2', 'log2(8)', '3'),
         ('expanded-log10', 'log10(100)', '2'),
         ('expanded-cbrt', 'cbrt(-8)', '-2'),
         ('expanded-constant-e', 'e+0', '2.7182818285'),
         ('expanded-constant-tau', 'tau+0', '6.2831853072'),
         ('expanded-constant-phi', 'phi+0', '1.6180339887'),
         ('expanded-constant-pi', 'π+0', '3.1415926536'),
         ('expanded-constant-product', '2*π', '6.2831853072'),
         ('expanded-nested-trig', 'sin(cos(1))', '0.5143952585'),
         ('fidelity-ounce-alias', 'max(1ounce,0oz)', '1 oz'),
         ('fidelity-singular-hour', 'max(1h,30min)', '1 hour'),
         ('fidelity-avg', 'avg(1,2,3)', '2'),
         ('fidelity-avg-unit', 'avg(1h,30min)', '0.75 hours'),
         ('fidelity-avg-base', 'avg(0x1,2)', '1.5'),
         ('fidelity-gcd-fraction', 'gcd(1.5,2)', '0.5'),
         ('fidelity-gcd-tiny', 'gcd(1e-28,1e-28)', '1e-28'),
         ('fidelity-floor-unit', 'floor(1.1ft)', '1'),
         ('fidelity-floor-base', 'floor(0x10)', '16'),
         ('fidelity-mod-negative', '-0.1%2', '1.9'),
         ('fidelity-mod-exact', '9007199254740993%2', '1'),
         ('fidelity-money-tiny', '$9.99999999996e-9 split 1', '$1e-8'),
         ('fidelity-money-small', '$0.004 split 1', '$0.004'),
         ('fidelity-money-large', '$1e18 split 1', '$1,000,000,000,000,000,000.00'),
         ('fidelity-percent-large', '79228162514264337593543950335 is what %', '7.9228162514e30%'),
         ('fidelity-percent-exact', '999999999999999.9999 is what %', '99,999,999,999,999,999.99%'),
         ('fidelity-base-fraction', '0x10+0.5', '16.5'),
         ('fidelity-base-negative-shift', '0x1<<-1', '0x1'),
         ('fidelity-base-operator', '0x2+-2^2', '0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFE'),
         ('base-hex-add', '0xFF+1', '0x100'),
         ('base-binary-add', '0b1010+1', '0b1011'),
         ('base-division', '0x10/2', '8'),
         ('base-fraction', '0x10/3', '5.3333333333'),
         ('base-modulo', '0x10%3', '0x1'),
         ('base-reversed', '1+0xFF', '0x100'),
         ('base-mixed', '0b10+0x10', '0b10010'),
         ('base-bitwise', '0xF & 0x3', '0x3'),
         ('base-suffix', '(0xF+1) to decimal', '16'),
         ('base-function', 'abs(-0xF)', '0xF'),
         ('unit-sum-duration', 'sum(1h,30min)', '1.5 hours'),
         ('unit-max-minutes', 'max(30min,1h)', '60 min'),
         ('unit-nested-duration', 'sum(1h,sum(30min,15min))', '1.75 hours'),
         ('unit-max-convert', 'max(1h,30min) to min', '60 min'),
         ('unit-round', 'round(1.25h,1)', '1.3 hours'),
         ('unit-min-length', 'min(1km,500m)', '0.5 km'),
         ('unit-max-compound', 'max(2hours 30min,200min)', '3 hours 20 min'),
         ('unit-min-compound', 'min(2hours 30min,200min)', '2 hours 30 min'),
         ('unit-average-duration', 'average(1h,30min)', '0.75 hours'),
         ('unit-gcd-duration', 'gcd(60min,30min)', '30 min'),
         ('unit-sum-minutes', 'sum(30min,1h)', '90 min'),
         ('unit-abs-duration', 'abs(-2h)', '2 hours'),
         ('unit-sum-mass', 'sum(1kg,500g)', '1.5 kg'),
         ('comma-bare', '1,2', '1.2'),
         ('comma-bare-long', '1,2345', '1.2345'),
         ('comma-bare-zero', '0,5', '0.5'),
         ('comma-bare-negative', '-1,2', '-1.2'),
         ('comma-bare-large', '1234,567', '1,234.567'),
         ('comma-add', '1,2+1', '2.2'),
         ('comma-grouped-add', '1,234+1', '1,235'),
         ('local-comma-explicit-group', '=1,234', '1,234'),
         ('local-comma-explicit-decimal', '=1,234.5', '1,234.5'),
         ('local-explicit-not-equal', '=if(1!=2,1,0)', '1'),
         ('comma-sin', 'sin(1,2)', '0.932039086'),
         ('comma-nested-group', 'sum((1,234),2)', '1,236'),
         ('comma-nested-decimal', 'sum((1,2),3)', '4.2'),
         ('comma-money', '$1,20 split 2', '$0.60'),
         ('comma-discount', '25% off $1,20', '$0.90'),
         ('comma-ratio', '1,2 as % of 8', '15%'),
         ('comma-percentage', '1,2 is what %', '120%'),
         ('comma-unit', '1,2 m to cm', '120 cm'),
         ('implicit-pi', '2π', '6.2831853072'),
         ('implicit-power-binding', '2pi^2', '39.4784176044'),
         ('implicit-parentheses-power', '2(3+4)^2', '196'),
         ('implicit-nested-function', 'sum(2pi,3)', '9.2831853072'),
         ('implicit-unit', '2(3m)', '6 m'),
         ('implicit-base', '0x2(3)', '0x6'),
         ('implicit-percent-tight', '5%(3)pi', '0.471238898'),
         ('implicit-percent-spaced', '5 % (3)pi', '6.2831853072'),
         ('implicit-percent-type', '2pi%/2', '3.1415926536%'),
         ('factorial-fraction', '0.5!', '0.8862269255'),
         ('factorial-power', '3!^2', '36'),
         ('factorial-repeat', '3!!', '720'),
         ('factorial-base', '0x3!', '6'),
         ('factorial-unit', '3h!', '6'),
         ('factorial-infinity', '171!', '∞'),
         ('factorial-infinity-reciprocal', '1/171!', '0'),
         ('factorial-implicit-power', '2pi!^2', '1,515,614.4081656947'),
         ('dimension-speed', '1 m/s to km/h', '3.6 km/h'),
         ('dimension-area', '10m*2m', '20 m²'),
         ('dimension-spaced-divide', '1 km / 2 s', '0.5 km/s'),
         ('dimension-spaced-product', '1 kg * 2 m', '2 kg·m'),
         ('dimension-density', '1 kg/m3 to g/cm3', '0.001 g/cm³'),
         ('dimension-duration', '1h+1s', '1 hour 1 s'),
         ('implicit-percent-power-base', '50%pi^2', '2.4674011003'),
         ('implicit-percent-exponent', '2pi^50%', '2.5066282746'),
         ('implicit-factorial-percent', '2pi!+50%', '1,846.6543851985'),
         ('implicit-mixed-base-cancel', '0x2pi-2pi', '0'),
         ('implicit-mixed-base-zero', '0x2pi*0', '0'),
         ('pace-speed', '5 min/km to km/h', '12 km/h'),
         ('pace-conversion', '5 min/km to min/mile', '8.04672 min/mi'),
         ('data-rate', '100 Mbps to MB/s', '12.5 MB/s'),
         ('data-size', '1 GB to MiB', '953.6743164063 MiB'),
         ('music-note-frequency', 'A4 to Hz', '440 Hz'),
         ('music-flat-frequency', 'Bb4 to Hz', '466.1637615181 Hz'),
         ('music-frequency-note', '277.18 Hz to note', 'C#4'),
         ('music-frequency-conversion', '440 Hz to kHz', '0.44 kHz'),
         ('chemistry-heavy-element', 'molar mass Og', '294 g/mol'),
         ('chemistry-group', 'molar mass Al2(SO4)3', '342.132 g/mol'),
         ('chemistry-moles-mass', '1 mol H2O to grams', '18.015 g'),
         ('chemistry-mass-moles', '18.015 g H2O to mol', '1 mol'),
         ('chemistry-millimoles-mass', '1 mmol H2O to g', '0.018015 g'),
         ('chemistry-mol-millimol', '1 mol to mmol', '1,000 mmol'),
         ('concentration-slash', '1 mol/L to mmol/L', '1 mmol/L'),
         ('concentration-slash-to-per', '1 mol/L to mol per L', '0.001 mol/L'),
         ('concentration-per', '1 mol per L to mmol per L', '1,000 mmol/L'),
         ('concentration-per-to-slash', '1 mol per L to mol/L', '1,000 ᴍ'),
         ('concentration-reverse', '1 mmol/L to mol/L', '1 ᴍ'),
         ('chemistry-mass-prefix', 'molar mass H2O+CO2', '18.015 g/mol'),
         ('chemistry-mass-hydrate-prefix', 'molar mass CuSO4·5H2O', '159.602 g/mol'),
         ('compound-compact-multiply', '2*3m/s', '6 m/s'),
         ('compound-spaced-multiply', '3 m / s * 2', '6 m/s'),
         ('compound-compact-divide', '3m/s/2', '1.5 m/s'),
         ('compound-spaced-divide', '3 m / s / 2', '1.5 m/s'),
         ('compound-parentheses', '(3m/s)*2', '6 m/s'),
         ('compound-negative', '3 m/s * -2', '-6 m/s'),
         ('compound-convert', '2 * 3 m/s to km/h', '21.6 km/h'),
         ('compound-chained', '3 m/s / 2 / 3', '0.5 m/s'),
         ('compound-area', '3 m² / 2', '1.5 m²'),
         ('compound-force', '3 N * 2', '6 N'),
         ('compound-power', '3 W / 2', '1.5 W'),
         ('compound-sum', 'sum(3 m/s, 2 m/s)', '5 m/s'),
         ('compound-average', 'avg(3 m/s, 2 m/s)', '2.5 m/s'),
         ('compound-minimum', 'min(3 m/s, 2 m/s)', '2 m/s'),
         ('compound-round', 'round(3.2 m/s)', '3 m/s'),
         ('compound-add-chain', '1 m/s + 2 m/s + 3 m/s', '6 m/s'),
         ('compound-add-mixed', '1 m/s + 2 km/h + 3 mph', '2.8966755556 m/s'),
         ('compound-add-precedence', '1 m/s + 2 m/s * 3', '7 m/s'),
         ('compound-add-parentheses', '(1 m/s + 2 m/s) * 3', '9 m/s'),
         ('compound-add-sum', 'sum(1 m/s, 2 km/h, 3 mph)', '2.8966755556 m/s'),
         ('compound-small-scientific', '0.0000001 m/s to km/h', '3.6e-7 km/h'),
         ('compound-tera', '1000000000000 m/s', '1T m/s'),
         ('compound-peta', '1000000000000000 m/s', '1P m/s'),
         ('compound-cutoff-exact', '100000000000000000 m/s', '100P m/s'),
         ('compound-cutoff-above', '100000000000000000.1 m/s', '1e17 m/s'),
         ('compound-cutoff-negative', '-100000000000000001 m/s', '-1e17 m/s'),
         ('compound-horsepower-regression', '100000000000000000000 watt to horsepower', '1.3410220896e17 hp'),
         ('alias-square-feet', '2 square feet * 2', '4 ft²'),
         ('alias-speed-chain', '1 ft/s + 2 m/s + 3 ft/s', '10.56167979 ft/s'),
         ('alias-hour-chain', '1 km/hour + 2 m/s + 3 km/hour', '11.2 km/h'),
         ('alias-derived-rate', '10 km / 2 h', '5 km/hour'),
         ('meter-default-lower', '1 m', '3 feet 3.3700787402 inches'),
         ('meter-default-upper', '1 M', '3 feet 3.3700787402 inches'),
         ('meter-default-compound', '1 m 1 cm', '3 feet 3.7637795276 inches'),
         ('meter-parenthesized', '(1 m)', '1 m'),
         ('meter-arithmetic', '1 m * 1', '1 m'),
         ('ordinary-small-evaluated', '0.0000001 m * 1', '1e-7 m'),
         ('ordinary-small-conversion', '0.000000001 m to cm', '1e-7 cm'),
         ('ordinary-large-conversion', '9007199254740993 m to cm', '9.0071992547e17 cm'),
         ('ordinary-large-boundary', '100000000000000001 m * 1', '1e17 m'),
         ('area-centimeter-conversion', '2 m² to cm²', '20,000 cm²'),
         ('area-centimeter-reverse', '1 cm² to m²', '0.0001 m²'),
         ('area-centimeter-product', '2 cm * 3 cm to cm²', '6 cm²'),
         ('area-centimeter-small', '1 cm² to km²', '1e-10 km²'),
         ('area-centimeter-alias', '1 square centimetre to m²', '0.0001 m²'),
         ('reciprocal-unparenthesized', '2 / 3 m', '0.6666666667 m'),
         ('reciprocal-parenthesized', '2 / (3 m)', '0.6666666667 1/m'),
         ('reciprocal-conversion', '2 / (3 m/s) to s/m', '0.6666666667 s/m'),
         ('reciprocal-area', '2/(3 cm²)', '0.6666666667 1/cm²'),
         ('reciprocal-grouped-scalar-unit', '(2 / 3) m', '0.6666666667 m'),
         ('reciprocal-multiply-scalar', '2 / (3 m) * 2', '1.3333333333 1/m'),
         ('reciprocal-implicit-scalar', '2 / (3 m)(1)', '0.6666666667 1/m'),
         ('unit-power-literal', '2 m^2', '2 m²'),
         ('unit-power-spaced', '2 m ^ 2', '4 m²'),
         ('unit-power-negative', '-2 m ^ 2', '-4 m²'),
         ('unit-power-negative-grouped', '(-2 m)^2', '4 m²'),
         ('unit-power-associative', '2 m ^ 2 ^ 3', '256 m⁸'),
         ('unit-power-km-reciprocal', '2 km ^ -1', '0.5 1/km'),
         ('unit-power-cm-cube', '2 cm ^ 3', '8 cm³'),
         ('unit-power-ft-cube', '2 ft ^ 3', '8 ft³'),
         ('unit-power-mi-cube', '2 mi ^ 3', '8 mi³'),
         ('unit-power-g-cube', '2 g ^ 3', '8 g³'),
         ('unit-power-km-one', '2 km ^ 1', '2,000 m'),
         ('unit-power-second-reciprocal', '2 s ^ -1', '0.5 Hz'),
         ('unit-power-ft-conversion', '2 ft ^ 1 to ft', '2 feet'),
         ('unit-power-hour-square', '2 h ^ 2', '4 hr²'),
         ('unit-power-hour-one', '2 h ^ 1', '7,200 s'),
         ('unit-power-hour-reciprocal', '2 h ^ -1', '0.0001388889 Hz'),
         ('unit-power-hour-reciprocal-conversion', '2 h ^ -1 to min', '120 min'),
         ('unit-power-scalar-exponent', '2 m * 3 ^ 2', '18 m'),
         ('unit-power-scalar-multiplier', '2 * 3 m ^ 2', '18 m²'),
         ('unit-power-multiply-scalar', '2 m ^ 2 * 3', '12 m²'),
         ('unit-power-add-area', '2 m ^ 2 + 3 m²', '7 m²'),
         ('unit-power-add-trailing-plus', '2 m ^ 2 + 3 m² +', '7 m²'),
         ('unit-product-add-trailing-plus', '2 m * 3 m + 2 m² +', '8 m²'),
         ('unit-power-ratio-add', '(2 m ^ 2) / (1 m ^ 2) + 1', '5'),
         ('unit-speed-power', '2 m/s ^ 2', '2 m/s²'),
         ('unit-speed-power-grouped', '(2 m/s)^2', '4 Gy'),
         ('unit-speed-power-kmh', '2 km/h ^ 2', '0.000154321 m/s²'),
         ('unit-power-incomplete', '2 m ^', '2 m'),
         ('unit-trailing-plus', '1 m/s + 2 m/s +', '3 m/s'),
         ('unit-group-trailing-plus', '(1 m/s + 2 m/s) +', '3 m/s'),
         ('reciprocal-explicit', '=2 / (3 m)', '0.6666666667 1/m'),
         ('unit-power-explicit', '=2 m ^ 2', '4 m²'),
         ('unit-trailing-plus-explicit', '=1 m/s + 2 m/s +', '3 m/s'),
         ('chain-volume', '2 m * 3 m * 4 m', '24 m³'),
         ('chain-area-ratio-add', '2 m² / 2 m² + 1', '2'),
         ('chain-repeated-cancellation', '1 m * 1 ft / 1 m / 1 ft', '1'),
         ('chain-cubic-power-nine', '1 m³ * 1 m³ * 1 m³', '1 m⁹'),
         ('chain-cubic-power-twelve', '1 m³ * 1 m³ * 1 m³ * 1 m³', '1 m¹²'),
         ('chain-area-divide-repeated', '2 m² / 3 m² / 4 m²', '0.1666666667 m²'),
         ('chain-area-divide-mixed', '2 m² / 3 ft² / 4 m²', '1.7939850695 m²'),
         ('chain-length-divide-time', '2 ft / 3 m / 4 s', '0.0508 s'),
         ('chain-divide-four-lengths', '2 m / 3 m / 4 m / 5 m', '0.0333333333'),
         ('chain-volume-divide-time-four', '1 m³ / (1 s * 1 s * 1 s * 1 s)', '1 m³/s⁴'),
         ('chain-length-divide-time-five', '1 m / (1 s * 1 s * 1 s * 1 s * 1 s)', '1 m/s⁵'),
         ('chain-length-times-time-four', '1 m * 1 s * 1 s * 1 s * 1 s', '1 m·s⁴'),
         ('chain-length-divide-time-ten', '1 m / (1 s * 1 s * 1 s * 1 s * 1 s * 1 s * 1 s * 1 s * 1 s * 1 s)', '1 m/s¹⁰'),
         ('chain-cancel-length', '2 m * 3 m / 2 m', '3 m'),
         ('chain-acceleration', '2 m / (3 s * 2 s)', '0.3333333333 m/s²'),
         ('chain-grouped-speed', '(2 m / 3 s) * 2 s', '1.3333333333 m'),
         ('chain-cancel-time', '2 m * 3 s / 2 s', '3 m'),
         ('chain-speed-time', '2 m/s * 3 s', '6 m'),
         ('chain-speed-time-scalar', '2 m/s * 3 s * 4', '24 m'),
         ('chain-momentum', '2 kg * 3 m / 2 s', '3 kg·m/s'),
         ('chain-force', '2 kg * 3 m / 2 s^2', '3 N'),
         ('chain-energy', '1 N * 2 m', '2 J'),
         ('chain-power-time', '1 W * 2 s', '0.0005555556 Wh'),
         ('chain-speed-length', '3 m/s * 2 m', '6 m/s·m'),
         ('chain-speed-time-second', '3 m/s * 2 s', '6 m'),
         ('chain-speed-per-time', '3 m/s / 2 s', '1.5 m/s²'),
         ('chain-force-explicit', '=2 kg * 3 m / 2 s^2', '3 N'),
         ('unit-power-grouped-exponent', '2 m ^ (1+1)', '4 m²'),
         ('unit-power-conversion', '2 m ^ 2 to ft²', '43.0556416668 ft²'),
         ('unit-power-trailing-plus', '2 m ^ 2 +', '4 m²'),
         ('unit-product-trailing-plus', '2 m * 3 m +', '6 m²'),
         ('unit-power-boundary', '1 m ^ 127', '1 m¹²⁷'),
         ('chain-mixed-unit-cancellation', '1 m * 1 ft / 1 m', '0.3048 m'),
         ('chain-area-length', '2 m² / 2 m', '1 m'),
         ('chain-centimeter-area-length', '2 cm² / 2 cm', '0.01 m'),
         ('chain-area-times-length', '2 m² * 3 m', '6 m³'),
         ('chain-area-times-area', '2 m² * 3 m²', '6 m⁴')]

INVALID_CASES = [
    ('expanded-invalid-asin', 'asin(1.1)'),
    ('expanded-invalid-acosh', 'acosh(0)'),
    ('expanded-invalid-atanh', 'atanh(1)'),
    ('expanded-invalid-log2', 'log2(0)'),
    ('expanded-invalid-exp', 'exp(1000)'),
    ('expanded-invalid-unit', 'cbrt(1h)'),
    ('expanded-invalid-empty', 'cbrt()'),
    ('expanded-invalid-arity', 'sin(1, 2)'),
    ('fidelity-avg-single', 'avg(1)'),
    ('fidelity-base-percent', '0x1%-2'),
    ('overflow', '79228162514264337593543950335+1'),
    ('overflow-half', '79228162514264337593543950335+0.5'),
    ('round-negative-boundary', 'round(1,-29)'),
    ('overflow-cancelled', '(79228162514264337593543950335+1)-1'),
    ('divide-zero', '1/0'),
    ('shift-decimal-overflow', '0x1<<96 to decimal'),
    ('shift-overflow', '0x1<<127'),
    ('comma-invalid-mixed', '1,23.5+1'),
    ('comma-invalid-groups', '1,234,56+1'),
    ('comma-invalid-hex', '0x1,234+1'),
    ('comma-invalid-scientific', '1e1,2+1'),
    ('comma-search-grouped', '1,234'),
    ('comma-search-grouped-large', '123,456'),
    ('comma-search-grouped-decimal', '1,234.5'),
    ('implicit-invalid-name', '2foo'),
    ('implicit-invalid-sum', '2sum(1,2)'),
    ('implicit-invalid-hex-suffix', '2pi to hex'),
    ('factorial-invalid-negative', '(-3)!'),
    ('factorial-invalid-cancel-infinity', '171!-171!'),
    ('factorial-invalid-zero-infinity', '0*171!'),
    ('factorial-invalid-mod-infinity', '171!%2'),
    ('factorial-invalid-sin-infinity', 'sin(171!)'),
    ('dimension-invalid-conversion', '1 kg to m/s'),
    ('dimension-divide-zero', '1m/0s'),
    ('pace-invalid-reverse', '12 km/h to min/km'),
    ('pace-invalid-zero', '0 min/km to km/h'),
    ('music-invalid-sharp', 'A#4 to Hz'),
    ('chemistry-invalid-element', 'molar mass Xx2'),
    ('chemistry-invalid-zero-mass', '1 g H0 to mol'),
    ('chemistry-invalid-group', 'molar mass Ca(OH'),
    ('chemistry-invalid-amount-hydrate', '1 mol CuSO4·5H2O to g'),
    ('chemistry-invalid-amount-trailing', '1 mol H2O garbage to g'),
    ('chemistry-invalid-unbalanced', 'molar mass H2O)'),
    ('compound-divide-zero', '3 m/s / 0'),
    ('compound-density-rejected', '3 kg/m³ * 2'),
    ('compound-add-incompatible', '1 m/s + 2 m'),
    ('compound-add-divide-zero', '1 m/s + 2 m/s / 0'),
    ('compound-add-density-rejected', '1 kg/m³ + 2 kg/m³ + 3 kg/m³'),
    ('area-centimeter-incompatible', '1 cm² to m'),
    ('area-meter-incompatible', '1 m² to cm'),
    ('reciprocal-divide-zero', '2 / (0 m)'),
    ('reciprocal-incompatible', '2 / (3 m) to m'),
    ('unit-power-zero-negative', '0 m ^ -1'),
    ('unit-power-fractional', '2 m ^ 0.5'),
    ('unit-trailing-double-plus', '1 m/s + 2 m/s ++'),
    ('unit-trailing-nested-plus', '1 m/s + (2 m/s +)'),
    ('unit-trailing-incompatible', '1 m/s + 2 s +'),
    ('unit-power-over-boundary', '1 m ^ 128'),
    ('unit-power-under-boundary', '1 m ^ -129'),
]

def run(*args, **kwargs):
    result = subprocess.run(list(map(str, args)), capture_output=True, text=True, **kwargs)
    if result.returncode:
        raise RuntimeError(f'command failed ({result.returncode}): {args[0]}: {result.stderr.strip()}')
    return result.stdout.strip()

def stop_group(process):
    try: os.killpg(process.pid, signal.SIGTERM)
    except ProcessLookupError: pass
    try: process.wait(timeout=2)
    except subprocess.TimeoutExpired: pass
    # Icon helpers can outlive the launcher and keep writing into its temporary directory.
    try: os.killpg(process.pid, signal.SIGKILL)
    except ProcessLookupError: pass
    process.wait()

def wait(test, label, timeout=30):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if gui.poll() is not None:
            raise AssertionError('launcher exited')
        if test(): return
        time.sleep(.15)
    raise AssertionError('timed out: ' + label)

with tempfile.TemporaryDirectory(prefix='xcast-unit-acceptance-') as tmp:
    base = Path(tmp)
    data = base / 'data'; data.mkdir()
    (data / 'language.json').write_text('"en"')
    (data / 'launcher-settings.json').write_text('{"hotkey":"ctrl+alt+meta+F16"}')
    (data / 'file-search.json').write_text(json.dumps([str(base)]))
    appdir = Path.home() / 'Applications'
    appdir.mkdir(exist_ok=True)
    name = '1Password XCast Fixture ' + uuid.uuid4().hex
    fixture = appdir / (name + '.app')
    fixture.mkdir()  # fails instead of replacing an existing application
    ax, capture = base / 'ax', base / 'capture'
    gui = backdrop = None
    try:
        run('swiftc', ROOT / 'scripts/acceptance/native-ax.swift', '-o', ax)
        run(ax, '--check')
        capture_source = (ROOT / 'scripts/acceptance/text-expansion-fixture.swift').read_text()
        capture_source = capture_source.replace(
            'guard let window = targets.first(where: { $0.windowLayer == 0 }) else { exit(1) }',
            'guard let window = targets.first(where: { $0.windowLayer == 0 }) else { fputs("capture: no target layer-0 window\\n", stderr); exit(1) }')
        capture_source = capture_source.replace(
            '}) else { exit(1) }\n            let owned',
            '}) else { fputs("capture: no display or backdrop containing target frame\\n", stderr); exit(1) }\n            let owned')
        capture_source = capture_source.replace(
            '}) else { exit(1) }\n            // SCDisplay.width',
            '}) else { fputs("capture: no matching NSScreen\\n", stderr); exit(1) }\n            // SCDisplay.width')
        capture_source = capture_source.replace(
            'guard scale.isFinite, scale >= 1, scale <= 4 else { exit(1) }',
            'guard scale.isFinite, scale >= 1, scale <= 4 else { fputs("capture: invalid display scale\\n", stderr); exit(1) }')
        capture_source = capture_source.replace(
            'guard let png = bitmap.representation(using: .png, properties: [:]) else { exit(1) }',
            'guard let png = bitmap.representation(using: .png, properties: [:]) else { fputs("capture: PNG encoding failed\\n", stderr); exit(1) }')
        diagnostic_source = base / 'capture-diagnostic.swift'
        diagnostic_source.write_text(capture_source)
        run('swiftc', diagnostic_source, '-o', capture)
        env = dict(os.environ, XCAST_DATA_DIR=str(data), XCAST_LANGUAGE='en',
                   XCAST_SAAS_KEYCHAIN_SERVICE='dev.xcast.acceptance.unit.' + uuid.uuid4().hex,
                   TMPDIR=str(base) + '/')
        for key in ('XCAST_DEV_LAUNCH', 'XCAST_SYNC_URL', 'XCAST_SYNC_TOKEN', 'XCAST_FILE_SEARCH_ROOTS'):
            env.pop(key, None)
        backdrop = subprocess.Popen([str(capture), 'backdrop'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        time.sleep(.5)
        gui = subprocess.Popen([str(BINARY)], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        def rows():
            result = subprocess.run([str(ax), str(gui.pid)], capture_output=True, text=True)
            return json.loads(result.stdout) if result.returncode == 0 else []
        def search(query):
            for attempt in range(3):
                run(ax, gui.pid, 'set', 'input', query)
                try:
                    wait(lambda: any(r.get('id') == 'input' and r.get('value') == query for r in rows()),
                         'input for ' + repr(query), timeout=5)
                    return
                except AssertionError:
                    if gui.poll() is not None or attempt == 2:
                        raise
                    print(f'AX input retry {attempt + 1} for {query!r}', file=sys.stderr, flush=True)
        def entries():
            return [r for r in rows() if str(r.get('id', '')).startswith('entry:')]
        def save(label, expected_id, title):
            wait(lambda: any(r.get('id') == expected_id and r.get('label') == title for r in entries()), label)
            # Persist only the owned result; never retain unrelated catalog entries.
            matched = [r for r in entries() if r.get('id') == expected_id and r.get('label') == title]
            (OUT / (label + '.json')).write_text(json.dumps(matched, indent=2) + '\n')
            # A window image is safe only when every visible result belongs to this test.
            if all(r.get('id') == expected_id for r in entries()):
                run(capture, 'capture-owned', gui.pid, backdrop.pid, OUT / (label + '.png'))
        wait(lambda: any(r.get('id') == 'input' for r in rows()), 'startup')
        for label, query, title in CASES:
            search(query)
            save(label, 'entry:calculator:' + query.removeprefix('=').strip(), title)
            if label.startswith('comma-'):
                saved = json.loads((OUT / (label + '.json')).read_text())
                assert all(r.get('value') == 'Copy result · ' + query for r in saved), label + ': original expression missing from subtitle'
        for label, query in INVALID_CASES:
            search(query)
            wait(lambda: not any(str(r.get('id', '')).startswith('entry:calculator:') for r in entries()), label)
            # Allow asynchronous search to settle before asserting absence.
            time.sleep(2)
            calculator_rows = [r for r in entries() if str(r.get('id', '')).startswith('entry:calculator:')]
            assert not calculator_rows, label + ': unexpected calculator result'
            (OUT / (label + '.json')).write_text('[]\n')
        search('1Password')
        fixture_id = 'entry:app:' + str(fixture)
        wait(lambda: any(r.get('id') == fixture_id for r in entries()), '1Password fixture')
        assert not any(str(r.get('id', '')).startswith('entry:calculator:') for r in entries()), '1Password routed as calculation'
        (OUT / '1password-exact.json').write_text(json.dumps([r for r in entries() if r.get('id') == fixture_id], indent=2) + '\n')
        search(name)
        save('1password-fixture', fixture_id, name)
        (OUT / 'result.json').write_text(json.dumps({'passed': True, 'cases': CASES,
            'invalid_cases': INVALID_CASES, 'onepassword_exact_query': True, 'fixture_search': True,
            'executable_sha256': hashlib.sha256(BINARY.read_bytes()).hexdigest(),
            'catalog': 'normal startup app metadata scan; only owned AX rows retained',
            'screenshots': 'owned window and backdrop, only when every result is the owned expected entry'}, indent=2) + '\n')
    finally:
        for process in (gui, backdrop):
            if process:
                stop_group(process)
        shutil.rmtree(fixture)
