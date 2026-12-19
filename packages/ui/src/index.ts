// @strata/ui : le design commun des applis Strata.
// Le CSS s'importe à part : import '@strata/ui/styles.css';
export * from './theme';
export * from './i18n';
export * from './format';
export { useMenuKeys } from './menuKeys';
export { Brand, FigaroF, AudioVisuel } from './components/Brand';
export { Empty, InfoTip, Switch, Segmented, Choice, Badge, Dot, type SegOption, type Tone } from './components/basics';
export { Card, ChangeTag, Field, FieldGrid, Was, type FieldChange, SaveBar, useLeaveGuard, canLeave, type LeaveOptions } from './components/settings';
export { NumberField, TextInput, evalExpr, installNumberWheel, type NumberFieldProps, type TextInputProps } from './components/fields';
export { Dropdown, type DropOption, type DropdownProps } from './components/Dropdown';
export { ContextMenu, ContextMenuHost, openContextMenu, closeContextMenu, type MenuItem, type MenuNote, type MenuEntry } from './components/ContextMenu';
export { confirmDialog, promptDialog, alertDialog, DialogHost, type ConfirmOptions, type PromptOptions, type AlertOptions } from './components/dialogs';
export { toast, dropToast, Toasts, type ToastKind, type ToastAction } from './components/Toasts';
/** Pastille du serveur dans la barre du haut : gardée pour les plugins qui l'importent (Sound). */
export { StatusPill, type MachineLoad } from './components/StatusPill';
export { SidePage, Page, NavSection, NavItem, NavToggle, useNavDrawer, PageHead, SubTabs, type NavItemProps, type SubTab, type PageFig } from './components/SidePage';
export {
  Button, IconButton, Tooltip, Status, Tag, Checkbox, RadioGroup, Slider, Meter, meterLevel, Stat, Stats, KeyValue, Section, Table, TableActions, Thumb, Banner, Tabs,
  type ButtonProps, type ButtonVariant, type IconButtonProps, type StatusTone, type RadioOption, type TabItem,
} from './components/system';
export { Dropdown as Select } from './components/Dropdown';
export { UserMenu, initial } from './components/UserMenu';
export { Login } from './components/Login';
export { Modal, type ModalSize } from './components/Modal';
export { Cockpit, Launcher, TopBar, openAppTab, nameTab, groupByApp, instanceKey, type CockpitApp, type CockpitServer, type CockpitInstance, type CockpitData } from './components/Cockpit';
export { Vu, VuLive, Flag, Kpi, Timecode, Volume, ServerClock, SourceRow, dbPos, VU_SCALE, VU_LED, type VuLevel, type VuProps } from './components/media';
export { installTooltips } from './tooltips';
export { installEscape } from './escape';
import './styles/index.css';
