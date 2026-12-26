import logo from './assets/logo.svg';
import styles from './badge.module.css';
import './badge.css';

export function Badge<T extends { label: string }>({ item, loud }: { item: T; loud: boolean }) {
  return (
    <span className={styles.badge} title={loud ? 'loud' : 'quiet'}>
      <img src={logo} alt="" />
      {loud && <b>!</b>} {item.label}
    </span>
  );
}
